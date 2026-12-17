//! Mu-law sessions, through the public session: what reaches Prism, what the
//! application receives, and the chunks refused before anything is sent.
use super::peer::{event, Peer};
use crate::{
    realtime::{
        protocol::decode, AudioChunk, RealtimeAudioFormat, RealtimeConnectOptions, RealtimeEvent,
        RealtimeEvents,
    },
    stt::TranscriptionOptions,
    Client, Error, ErrorKind, PcmEncoding, PcmFormat,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use bytes::Bytes;
use serde_json::json;

fn mulaw() -> RealtimeConnectOptions {
    RealtimeConnectOptions::default().audio_format(RealtimeAudioFormat::Mulaw)
}

/// Bytes whose values repeat every 251, so a dropped, repeated or reordered
/// 320-byte append shows.
fn mulaw_bytes(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i % 251) as u8).collect()
}

/// Send one reply whose audio arrives as `deltas`, and return the chunks the
/// application receives.
async fn reply_audio(p: &Peer, events: &mut RealtimeEvents, deltas: &[&[u8]]) -> Vec<AudioChunk> {
    p.send(json!({"type":"response.created","response":{"id":"r1"}}))
        .await;
    p.send(json!({"type":"response.output_item.added","response_id":"r1","output_index":0,"item":{"type":"message","id":"i1"}})).await;
    for delta in deltas {
        p.send(json!({"type":"response.audio.delta","response_id":"r1","item_id":"i1","output_index":0,"content_index":0,"delta":STANDARD.encode(delta)})).await;
    }
    let mut chunks = vec![];
    while chunks.len() < deltas.len() {
        if let RealtimeEvent::AudioDelta { audio, .. } = event(events).await.payload {
            chunks.push(audio);
        }
    }
    chunks
}

#[tokio::test]
async fn a_mulaw_session_asks_prism_for_mulaw_both_ways() {
    let mut p = Peer::new().await;
    let (client, s) = p.setup_with(mulaw()).await;
    let sent = p.update().await;
    assert_eq!(sent["input_audio_format"], "audio/PCMU", "{sent}");
    assert_eq!(sent["output_audio_format"], "audio/PCMU", "{sent}");
    // The peer echoes both, as Prism does.
    let info = s.info();
    assert_eq!(info.input_audio_format, RealtimeAudioFormat::Mulaw);
    assert_eq!(info.output_audio_format, RealtimeAudioFormat::Mulaw);
    client.close().await;
}

#[tokio::test]
async fn a_mulaw_session_still_reads_mulaw_after_a_labels_update() {
    let mut p = Peer::new().await;
    let (client, s) = p.setup_with(mulaw()).await;
    p.update().await;
    // Prism publishes the formats in every session view, not only the first.
    s.set_response_metadata(serde_json::from_value(json!({"step": "2"})).unwrap())
        .await
        .unwrap();
    p.update().await;
    let info = s.info();
    assert_eq!(info.input_audio_format, RealtimeAudioFormat::Mulaw);
    assert_eq!(info.output_audio_format, RealtimeAudioFormat::Mulaw);
    client.close().await;
}

#[tokio::test]
async fn a_pcm16_session_sends_what_it_sent_before() {
    for options in [
        RealtimeConnectOptions::default(),
        RealtimeConnectOptions::default().audio_format(RealtimeAudioFormat::Pcm16),
    ] {
        let mut p = Peer::new().await;
        let (client, s) = p.setup_with(options).await;
        let sent = p.update().await;
        assert_eq!(sent["input_audio_format"], "pcm16", "{sent}");
        // Prism releases before audio/PCMU refuse output_audio_format.
        assert!(sent.get("output_audio_format").is_none(), "{sent}");
        // The peer echoes only the input format, so the output format is
        // absent, as from an older Prism release.
        let info = s.info();
        assert_eq!(info.input_audio_format, RealtimeAudioFormat::Pcm16);
        assert_eq!(info.output_audio_format, RealtimeAudioFormat::Pcm16);
        client.close().await;
    }
}

#[tokio::test]
async fn mulaw_audio_reaches_prism_unchanged_in_40_ms_appends() {
    let mut p = Peer::new().await;
    let (client, s) = p.setup_with(mulaw()).await;
    p.update().await;
    let input = mulaw_bytes(800);
    s.send_audio(AudioChunk::new(input.clone(), PcmFormat::mulaw()))
        .await
        .unwrap();
    let mut sizes = vec![];
    let mut appended = vec![];
    for _ in 0..3 {
        let q = p.next("input_audio_buffer.append").await;
        let audio = STANDARD.decode(q["audio"].as_str().unwrap()).unwrap();
        sizes.push(audio.len());
        appended.extend(audio);
    }
    assert_eq!(sizes, [320, 320, 160]);
    assert_eq!(appended, input);
    // Each mu-law byte is a whole sample, so an odd count is complete.
    s.send_audio(AudioChunk::new(vec![0xff, 0x7f, 0x00], PcmFormat::mulaw()))
        .await
        .unwrap();
    let q = p.next("input_audio_buffer.append").await;
    assert_eq!(
        STANDARD.decode(q["audio"].as_str().unwrap()).unwrap(),
        [0xff, 0x7f, 0x00]
    );
    p.no_request().await;
    client.close().await;
}

#[tokio::test]
async fn a_mulaw_session_returns_reply_audio_as_8_khz_mulaw_bytes() {
    let mut p = Peer::new().await;
    let (client, s) = p.setup_with(mulaw()).await;
    p.update().await;
    let mut events = s.events().unwrap();
    let long = mulaw_bytes(333);
    let chunks = reply_audio(&p, &mut events, &[&[0xff], &long]).await;
    assert_eq!(chunks[0].data, Bytes::from_static(&[0xff]));
    assert_eq!(chunks[1].data, Bytes::from(long));
    for chunk in &chunks {
        assert_eq!(chunk.format, PcmFormat::mulaw());
        assert_eq!(
            (chunk.format.sample_rate, chunk.format.channels),
            (8_000, 1)
        );
        assert_eq!(chunk.format.encoding, PcmEncoding::Mulaw);
    }
    client.close().await;
}

#[tokio::test]
async fn a_pcm16_session_still_returns_24_khz_pcm16() {
    let mut p = Peer::new().await;
    let (client, s) = p.setup().await;
    p.update().await;
    let mut events = s.events().unwrap();
    let chunks = reply_audio(&p, &mut events, &[&[1, 2, 3, 4]]).await;
    assert_eq!(chunks[0].data, Bytes::from_static(&[1, 2, 3, 4]));
    assert_eq!(chunks[0].format, PcmFormat::new(24_000, 1));
    assert_eq!(chunks[0].format.encoding, PcmEncoding::Pcm16);
    client.close().await;
}

#[test]
fn the_session_format_decides_how_a_delta_decodes() {
    let one_byte = json!({"type":"response.audio.delta","response_id":"r1","item_id":"i1","output_index":0,"content_index":0,"delta":"/w=="}).to_string();
    let wire = decode(&one_byte, "session-1", RealtimeAudioFormat::Mulaw)
        .unwrap()
        .unwrap();
    let Some(RealtimeEvent::AudioDelta { audio, .. }) = wire.payload else {
        panic!("missing audio delta");
    };
    assert_eq!(audio.data, Bytes::from_static(&[0xff]));
    assert_eq!(audio.format, PcmFormat::mulaw());
    // A PCM16 frame is two bytes, so one byte is a broken frame.
    assert!(decode(&one_byte, "session-1", RealtimeAudioFormat::Pcm16).is_err());
}

#[tokio::test]
async fn a_chunk_in_the_other_format_is_refused_before_anything_is_sent() {
    for (options, chunk) in [
        // The SDK does not transcode: 8 kHz PCM16 is not mu-law.
        (
            mulaw(),
            AudioChunk::new(vec![0; 640], PcmFormat::new(8_000, 1)),
        ),
        (
            RealtimeConnectOptions::default(),
            AudioChunk::new(vec![0; 320], PcmFormat::mulaw()),
        ),
    ] {
        let mut p = Peer::new().await;
        let (client, s) = p.setup_with(options).await;
        p.update().await;
        let error = s.send_audio(chunk).await.unwrap_err();
        assert_eq!(error.kind(), ErrorKind::AudioFormat, "{error}");
        p.no_request().await;
        client.close().await;
    }
}

#[tokio::test]
async fn mulaw_other_than_8_khz_mono_is_refused_before_anything_is_sent() {
    let mut p = Peer::new().await;
    let (client, s) = p.setup_with(mulaw()).await;
    p.update().await;
    let mut wide = PcmFormat::mulaw();
    wide.sample_rate = 16_000;
    let mut stereo = PcmFormat::mulaw();
    stereo.channels = 2;
    for format in [wide, stereo] {
        let error = s
            .send_audio(AudioChunk::new(vec![0; 320], format))
            .await
            .unwrap_err();
        assert_eq!(error.kind(), ErrorKind::AudioFormat, "{format:?}");
    }
    p.no_request().await;
    client.close().await;
}

#[tokio::test]
async fn speech_to_text_refuses_mulaw_input() {
    let client = Client::builder().api_key("test").build().unwrap();
    let mut wide = PcmFormat::mulaw();
    wide.sample_rate = 16_000;
    // Mu-law at another rate gets the same answer, not mu-law's own rule, which
    // would point to a format speech-to-text then refuses.
    for format in [PcmFormat::mulaw(), wide] {
        // The refusal comes before a stream exists, so nothing can reach the service.
        let error = client
            .stt()
            .stream(
                futures_util::stream::empty::<Result<Bytes, Error>>(),
                TranscriptionOptions::new("en").input_format(format),
            )
            .unwrap_err();
        assert_eq!(error.kind(), ErrorKind::AudioFormat);
        assert!(
            error.to_string().contains("speech-to-text takes PCM16"),
            "{error}"
        );
    }
    client.close().await;
}
