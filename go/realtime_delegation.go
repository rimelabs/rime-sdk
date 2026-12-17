package rime

// rtDelegationLimit bounds both the open delegations and the ended ones kept.
const rtDelegationLimit = 128

// rtDelegationPhase is where one delegation is in its lifecycle. A delegation
// starts with session.delegation.created. Prism takes one answer for it, a
// function_call_output naming its ID, and ends it with session.delegation.done:
//
//	waiting --answer acknowledged--> answered --done--> ended
//	   \------------------------------done------------------/
//
// A delegation can end without an answer: the expert had none, or the timeout
// passed.
type rtDelegationPhase uint8

const (
	// Prism waits for the answer.
	rtDelegationWaiting rtDelegationPhase = iota
	// Prism took an answer; session.delegation.done follows.
	rtDelegationAnswered
	// session.delegation.done arrived.
	rtDelegationEnded
)

type rtDelegation struct {
	phase rtDelegationPhase
	// answer is the SHA-256 of the answer Prism acknowledged, nil before one.
	// The acknowledgment can complete after the delegation ended.
	answer *[32]byte
}

// rtDelegations holds each delegation of one session, by ID, oldest first. The
// worker owns it, as it owns tool-result state, so an answer's duplicate check
// and its recording happen on the worker. Ended delegations stay known for a
// while, so the same answer sent again is recognized and a different one is
// refused locally. The zero value is empty and ready to use.
type rtDelegations struct {
	byID  map[string]*rtDelegation
	order []string
}

// start records a delegation Prism handed over. A repeated ID changes nothing.
func (d *rtDelegations) start(id string) error {
	if d.byID[id] != nil {
		return nil
	}
	open := 0
	for _, delegation := range d.byID {
		if delegation.phase != rtDelegationEnded {
			open++
		}
	}
	if open >= rtDelegationLimit {
		return failure(ErrResourceLimit, "too many open delegations")
	}
	if d.byID == nil {
		d.byID = map[string]*rtDelegation{}
	}
	d.byID[id] = &rtDelegation{}
	d.order = append(d.order, id)
	return nil
}

// answer returns the digest of the answer Prism took, nil before one, and
// whether the delegation is known.
func (d *rtDelegations) answer(id string) (*[32]byte, bool) {
	delegation := d.byID[id]
	if delegation == nil {
		return nil, false
	}
	return delegation.answer, true
}

// answered records the answer Prism acknowledged. An ID this session does not
// know, such as a history result for another call, changes nothing.
func (d *rtDelegations) answered(id string, digest [32]byte) {
	delegation := d.byID[id]
	if delegation == nil {
		return
	}
	delegation.answer = &digest
	if delegation.phase == rtDelegationWaiting {
		delegation.phase = rtDelegationAnswered
	}
}

// end records session.delegation.done and forgets the oldest ended delegations
// beyond the limit.
func (d *rtDelegations) end(id string) {
	delegation := d.byID[id]
	if delegation == nil {
		return
	}
	delegation.phase = rtDelegationEnded
	ended := 0
	for _, delegation := range d.byID {
		if delegation.phase == rtDelegationEnded {
			ended++
		}
	}
	kept := d.order[:0]
	for _, id := range d.order {
		if ended > rtDelegationLimit && d.byID[id].phase == rtDelegationEnded {
			delete(d.byID, id)
			ended--
		} else {
			kept = append(kept, id)
		}
	}
	clear(d.order[len(kept):])
	d.order = kept
}
