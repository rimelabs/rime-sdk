# Changelog

## [0.1.0-alpha.26](https://github.com/rimelabs/rime-sdk/compare/go/v0.1.0-alpha.25...go/v0.1.0-alpha.26) (2026-12-29)


### Bug Fixes

* **deps:** bump github.com/coder/websocket from 1.8.16 to 1.8.17 in /go ([#176](https://github.com/rimelabs/rime-sdk/issues/176)) ([03dc266](https://github.com/rimelabs/rime-sdk/commit/03dc26632dddd6dda22815295b5f7136f9a0b976))
* **deps:** bump golang.org/x/net from 0.60.0 to 0.65.0 in /go ([#172](https://github.com/rimelabs/rime-sdk/issues/172)) ([36f4121](https://github.com/rimelabs/rime-sdk/commit/36f4121db833e66a407ff9d547d7b11235cbc51e))
* **deps:** bump google.golang.org/grpc from 1.85.0 to 1.86.0 in /go ([#174](https://github.com/rimelabs/rime-sdk/issues/174)) ([b61862b](https://github.com/rimelabs/rime-sdk/commit/b61862b6ce35712e3a7be68f3d86c5da6eb988a1))

## [0.1.0-alpha.25](https://github.com/rimelabs/rime-sdk/compare/go/v0.1.0-alpha.24...go/v0.1.0-alpha.25) (2026-12-17)


### Features

* add Prism client delegation across SDKs ([#158](https://github.com/rimelabs/rime-sdk/issues/158)) ([960636d](https://github.com/rimelabs/rime-sdk/commit/960636d1aaedfc51b1e3bc54ae4567012b0c84b8))
* add Prism session language across SDKs ([#157](https://github.com/rimelabs/rime-sdk/issues/157)) ([8e83440](https://github.com/rimelabs/rime-sdk/commit/8e83440af93321ca23ea7a6383dcbbad4a0db5a6))
* send the words the caller heard with an interrupted playback report ([#145](https://github.com/rimelabs/rime-sdk/issues/145)) ([72d3e6c](https://github.com/rimelabs/rime-sdk/commit/72d3e6c604ca52c52c6f3b107357d1526fbfbc1d))
* take and send G.711 mu-law in Prism sessions across SDKs ([#159](https://github.com/rimelabs/rime-sdk/issues/159)) ([9aa90f9](https://github.com/rimelabs/rime-sdk/commit/9aa90f9c24109c4d50f11098c0ad004abf8f7edd))


### Bug Fixes

* **deps:** bump github.com/coder/websocket from 1.8.14 to 1.8.16 in /go ([#104](https://github.com/rimelabs/rime-sdk/issues/104)) ([412c188](https://github.com/rimelabs/rime-sdk/commit/412c1887caa6adb260908499409b2df88ec2b3ec))
* **deps:** bump github.com/dlclark/regexp2 from 1.11.5 to 1.12.0 in /go ([#107](https://github.com/rimelabs/rime-sdk/issues/107)) ([536e5a2](https://github.com/rimelabs/rime-sdk/commit/536e5a2de33dd33190c2929e153e682f928dae5c))
* **deps:** bump github.com/santhosh-tekuri/jsonschema/v6 in /go ([#106](https://github.com/rimelabs/rime-sdk/issues/106)) ([547786b](https://github.com/rimelabs/rime-sdk/commit/547786be15956f3bb3b437d33b07589c91e1884e))
* **deps:** bump google.golang.org/grpc from 1.79.3 to 1.85.0 in /go ([#120](https://github.com/rimelabs/rime-sdk/issues/120)) ([56865b4](https://github.com/rimelabs/rime-sdk/commit/56865b41c77180206b53786eb2cf207f8975be7a))
* **deps:** bump rime-api from 0.4.0 to 0.6.0 in every SDK ([#164](https://github.com/rimelabs/rime-sdk/issues/164)) ([587713f](https://github.com/rimelabs/rime-sdk/commit/587713f030ea6919698d15e652924ce54850d13e))
* refuse misspelled delegation fields in TypeScript and correct the delegation docs ([#168](https://github.com/rimelabs/rime-sdk/issues/168)) ([dbd5860](https://github.com/rimelabs/rime-sdk/commit/dbd5860a7e211f80eb7c4d1cc8f1425fb1b52d77))
* refuse mu-law in speech-to-text before checking its rate, and correct the mu-law docs ([#169](https://github.com/rimelabs/rime-sdk/issues/169)) ([390089c](https://github.com/rimelabs/rime-sdk/commit/390089cc91ea4bdf519f316841ffa1ef893dcf59))

## [0.1.0-alpha.24](https://github.com/rimelabs/rime-sdk/compare/go/v0.1.0-alpha.23...go/v0.1.0-alpha.24) (2026-12-16)


### Features

* add Prism barge-in opener and empty reply settings across SDKs ([#156](https://github.com/rimelabs/rime-sdk/issues/156)) ([d9af31d](https://github.com/rimelabs/rime-sdk/commit/d9af31d611cfa4b8f749e3fc32c939f27e75560f))
* add Prism greeting, silence prompts and say across SDKs ([#155](https://github.com/rimelabs/rime-sdk/issues/155)) ([895a31f](https://github.com/rimelabs/rime-sdk/commit/895a31f09cf3ff3252b7fdd64f69a632f41fd902))
* **realtime:** let a Prism session set its reasoning effort ([#143](https://github.com/rimelabs/rime-sdk/issues/143)) ([8804fb8](https://github.com/rimelabs/rime-sdk/commit/8804fb88ea1851d82f571055dc7821ef7cd8c34f))


### Bug Fixes

* **go:** report the TTS deadline when the service enforces it first ([#160](https://github.com/rimelabs/rime-sdk/issues/160)) ([434aa44](https://github.com/rimelabs/rime-sdk/commit/434aa442eaa1d60f2249507c039626cce594ff77))

## [0.1.0-alpha.23](https://github.com/rimelabs/rime-sdk/compare/go/v0.1.0-alpha.22...go/v0.1.0-alpha.23) (2026-12-03)


### ⚠ BREAKING CHANGES

* Python, TypeScript, and Go only; Rust needs no changes. Python and TypeScript: SpeechEndReason gains "client_commit"; exhaustive handling of it needs a new case. Go: RealtimeConnectOptions and SessionInfo gain ClientEndsTurns; use keyed struct literals.

### Features

* add Prism context terms and custom lexicon across SDKs ([#140](https://github.com/rimelabs/rime-sdk/issues/140)) ([4b604f1](https://github.com/rimelabs/rime-sdk/commit/4b604f1e49dc5bc7d6772c757ae9c7542ffa7d90))
* support client-ended turns in Prism sessions ([#135](https://github.com/rimelabs/rime-sdk/issues/135)) ([bfa696c](https://github.com/rimelabs/rime-sdk/commit/bfa696c7a60891602e41c3c609a1f9b99b427002))


### Bug Fixes

* **examples:** keep the Rust and Go recorded Prism examples sending silence until the reply ends ([#139](https://github.com/rimelabs/rime-sdk/issues/139)) ([f48c54e](https://github.com/rimelabs/rime-sdk/commit/f48c54e709bd91fed4ed179069789a5d0d01b187))

## [0.1.0-alpha.22](https://github.com/rimelabs/rime-sdk/compare/go/v0.1.0-alpha.21...go/v0.1.0-alpha.22) (2026-11-17)


### ⚠ BREAKING CHANGES

* Rust and Go only; Python and TypeScript need no changes. Rust: SessionEvent, SessionInfo, RealtimeFault, RealtimeIdleTimeout, ReviewRequest, ResponseUsage, ResponseTruncation, and RealtimeEvent variants with named fields are non-exhaustive; build them with the new constructors instead of struct literals, and add `..` to patterns that list every field. Go: use keyed SpeechStopped struct literals.

### Features

* report Prism's turn minimum silence and catch up the protocol fixture ([#136](https://github.com/rimelabs/rime-sdk/issues/136)) ([09f0322](https://github.com/rimelabs/rime-sdk/commit/09f03225fb37a7615ba016d1200b1fe2f549f972))

## [0.1.0-alpha.21](https://github.com/rimelabs/rime-sdk/compare/go/v0.1.0-alpha.20...go/v0.1.0-alpha.21) (2026-11-13)


### ⚠ BREAKING CHANGES

* Config gains EnableTTSKeepalive. Replace positional Config literals with keyed fields, such as Config{APIKey: key, Model: "mistv3"}. HTTP/2 keepalive remains disabled by default; set EnableTTSKeepalive: true for the hosted Coda and Mist connections to opt in.
* distinguish billing refusals from authentication failures ([#130](https://github.com/rimelabs/rime-sdk/issues/130))

### Features

* add opt-in TTS keepalive across SDKs ([#134](https://github.com/rimelabs/rime-sdk/issues/134)) ([586a747](https://github.com/rimelabs/rime-sdk/commit/586a7471fb5c621117351e1bfdff99c9998e2599))


### Bug Fixes

* distinguish billing refusals from authentication failures ([#130](https://github.com/rimelabs/rime-sdk/issues/130)) ([8a4dd0c](https://github.com/rimelabs/rime-sdk/commit/8a4dd0cf5b2dd592320dca10634eca7e6ab0e1bd))

## [0.1.0-alpha.20](https://github.com/rimelabs/rime-sdk/compare/go/v0.1.0-alpha.19...go/v0.1.0-alpha.20) (2026-11-12)


### ⚠ BREAKING CHANGES

* Rust public structs and transcript event variants have new fields. Update explicit literals and exhaustive field patterns as documented in rust/README.md. Go callers must replace positional public struct literals with keyed fields. Full new-image end-to-end validation remains pending.

### Features

* add Prism settings and speech review callbacks ([#131](https://github.com/rimelabs/rime-sdk/issues/131)) ([107e5ce](https://github.com/rimelabs/rime-sdk/commit/107e5cee69d45f3ffe01d7e322d28993f95f819b))

## [0.1.0-alpha.19](https://github.com/rimelabs/rime-sdk/compare/go/v0.1.0-alpha.18...go/v0.1.0-alpha.19) (2026-11-03)


### Features

* support Coda timestamps across SDKs ([#126](https://github.com/rimelabs/rime-sdk/issues/126)) ([d7c2e3c](https://github.com/rimelabs/rime-sdk/commit/d7c2e3c0f909244633566f5c2f7a2ec9d0adf74c))

## [0.1.0-alpha.18](https://github.com/rimelabs/rime-sdk/compare/go/v0.1.0-alpha.17...go/v0.1.0-alpha.18) (2026-11-01)


### Features

* add realtime response holds across SDKs ([#121](https://github.com/rimelabs/rime-sdk/issues/121)) ([4729933](https://github.com/rimelabs/rime-sdk/commit/4729933648e7c55eaff83556577d0b52046afa6f))

## [0.1.0-alpha.17](https://github.com/rimelabs/rime-sdk/compare/go/v0.1.0-alpha.16...go/v0.1.0-alpha.17) (2026-10-30)


### Features

* expose realtime connection diagnostics across SDKs ([#116](https://github.com/rimelabs/rime-sdk/issues/116)) ([da50cf4](https://github.com/rimelabs/rime-sdk/commit/da50cf41b0ca4631c0c71e48ef31cd207ab5e713))

## [0.1.0-alpha.16](https://github.com/rimelabs/rime-sdk/compare/go/v0.1.0-alpha.15...go/v0.1.0-alpha.16) (2026-10-28)


### Features

* expose Prism reply labels and response data ([#114](https://github.com/rimelabs/rime-sdk/issues/114)) ([4a303a1](https://github.com/rimelabs/rime-sdk/commit/4a303a1b545019dea389f30d0c696e8f7e6cc6b1))

## [0.1.0-alpha.15](https://github.com/rimelabs/rime-sdk/compare/go/v0.1.0-alpha.14...go/v0.1.0-alpha.15) (2026-10-27)


### ⚠ BREAKING CHANGES

* Python and TypeScript SessionEvent payload unions now include ItemTruncated. Update exhaustive event handlers to accept ItemTruncated or the item.truncated kind. Handle unavailable retained text separately from an empty string. Rust's event enum remains non-exhaustive.

### Features

* expose realtime truncation events and summaries ([#112](https://github.com/rimelabs/rime-sdk/issues/112)) ([15d6802](https://github.com/rimelabs/rime-sdk/commit/15d6802f71c849ce08b1d0b46e78bd44d5dfc3b7))

## [0.1.0-alpha.14](https://github.com/rimelabs/rime-sdk/compare/go/v0.1.0-alpha.13...go/v0.1.0-alpha.14) (2026-10-27)


### Bug Fixes

* preserve Prism handshake error categories and diagnostics ([#110](https://github.com/rimelabs/rime-sdk/issues/110)) ([75568b2](https://github.com/rimelabs/rime-sdk/commit/75568b278afddd265a0a4f2c26c716ccb6b29514))

## [0.1.0-alpha.13](https://github.com/rimelabs/rime-sdk/compare/go/v0.1.0-alpha.12...go/v0.1.0-alpha.13) (2026-10-24)


### ⚠ BREAKING CHANGES

* Rust SessionInfo struct literals must add truncation: None. The optional field reports the policy published by the server.
* Go Prism service faults now match ErrRealtime instead of ErrStream. Rust service faults now use ErrorKind::Realtime instead of Stream. Keep fault inspection for code, scope, and retry classification.

### Features

* add Prism conversation history operations ([#108](https://github.com/rimelabs/rime-sdk/issues/108)) ([1f33051](https://github.com/rimelabs/rime-sdk/commit/1f330517163cd521bd03321a0728295f84da0316))
* add Prism history truncation controls ([#109](https://github.com/rimelabs/rime-sdk/issues/109)) ([b8b1aa1](https://github.com/rimelabs/rime-sdk/commit/b8b1aa172e69df650bfeda274bb91329f7e5bc52))


### Bug Fixes

* distinguish Prism faults and correct SDK release guidance ([#102](https://github.com/rimelabs/rime-sdk/issues/102)) ([b152abb](https://github.com/rimelabs/rime-sdk/commit/b152abb1ac4e5dabb92e747c04a6bc70aa72b60e))

## [0.1.0-alpha.12](https://github.com/rimelabs/rime-sdk/compare/go/v0.1.0-alpha.11...go/v0.1.0-alpha.12) (2026-10-23)


### ⚠ BREAKING CHANGES

* Rust RealtimeSession::info returns an owned SessionInfo snapshot instead of a reference so cloned handles can read current settings.

### Features

* expose Prism error retry classification ([#99](https://github.com/rimelabs/rime-sdk/issues/99)) ([c04309c](https://github.com/rimelabs/rime-sdk/commit/c04309c174c2eed82df3b676581c45cab2a95db6))
* **realtime:** request ids, reply labels, and the items a reply answers ([#95](https://github.com/rimelabs/rime-sdk/issues/95)) ([f33950b](https://github.com/rimelabs/rime-sdk/commit/f33950b2d0fdb960f4701c1a1ec208c0d539d5ec))
* support mid-session Prism settings updates in all SDKs ([#101](https://github.com/rimelabs/rime-sdk/issues/101)) ([83f5347](https://github.com/rimelabs/rime-sdk/commit/83f534761418217292fbbce8dbdc47454ad5ddb8))

## [0.1.0-alpha.11](https://github.com/rimelabs/rime-sdk/compare/go/v0.1.0-alpha.10...go/v0.1.0-alpha.11) (2026-10-23)


### Features

* add Prism realtime support to Rust and Go ([#96](https://github.com/rimelabs/rime-sdk/issues/96)) ([ab5a360](https://github.com/rimelabs/rime-sdk/commit/ab5a3608280b83dd8d01b343bd9aee6a4e89adf7))

## [0.1.0-alpha.10](https://github.com/rimelabs/rime-sdk/compare/go/v0.1.0-alpha.9...go/v0.1.0-alpha.10) (2026-10-21)


### ⚠ BREAKING CHANGES

* Rust TranscriptionUpdate and TypeScript TranscriptionUpdate include Delta/delta; exhaustive handlers must handle the new variant.

### Features

* add append-fragment STT streaming across SDKs ([369f04d](https://github.com/rimelabs/rime-sdk/commit/369f04dadfea9d3d8593d14283d64e3a1f36e4d1))

## [0.1.0-alpha.9](https://github.com/rimelabs/rime-sdk/compare/go/v0.1.0-alpha.8...go/v0.1.0-alpha.9) (2026-10-16)


### Features

* add unary STT transcription to all SDKs ([#80](https://github.com/rimelabs/rime-sdk/issues/80)) ([39427eb](https://github.com/rimelabs/rime-sdk/commit/39427eba7738e4f2fe0514a2cddaa219137dcc4d))

## [0.1.0-alpha.8](https://github.com/rimelabs/rime-sdk/compare/go/v0.1.0-alpha.7...go/v0.1.0-alpha.8) (2026-10-12)


### Features

* **tts:** add sample rates, time-scale control, and buffered audio output ([1856d0d](https://github.com/rimelabs/rime-sdk/commit/1856d0d6c00a46d7917b61d73bc7f2a8526c8bb0))

## [0.1.0-alpha.7](https://github.com/rimelabs/rime-sdk/compare/go/v0.1.0-alpha.6...go/v0.1.0-alpha.7) (2026-10-11)


### Bug Fixes

* **tts:** remove complete-text synthesis option ([#61](https://github.com/rimelabs/rime-sdk/issues/61)) ([4e3c133](https://github.com/rimelabs/rime-sdk/commit/4e3c1338dc9b129a0201a462f12fb414eeb520d1))

## [0.1.0-alpha.6](https://github.com/rimelabs/rime-sdk/compare/go/v0.1.0-alpha.5...go/v0.1.0-alpha.6) (2026-10-10)


### ⚠ BREAKING CHANGES

* Use synthesize for complete text and stream for incremental text in all SDKs. Go StreamSource becomes Stream. Rust synthesis moves under Client::tts(). Both methods return streaming audio.

### Features

* align TTS APIs and SDK example workflows ([#49](https://github.com/rimelabs/rime-sdk/issues/49)) ([bc2be77](https://github.com/rimelabs/rime-sdk/commit/bc2be779f7a845d51850fbe068a4cf6d95eab666))


### Bug Fixes

* **deps:** bump github.com/rimelabs/rime-api/go in /go ([#53](https://github.com/rimelabs/rime-sdk/issues/53)) ([866f2c6](https://github.com/rimelabs/rime-sdk/commit/866f2c66c43fb42fa049697de6f8ba60537c9480))

## [0.1.0-alpha.5](https://github.com/rimelabs/rime-sdk/compare/go/v0.1.0-alpha.4...go/v0.1.0-alpha.5) (2026-10-09)


### Features

* add streaming STT to Python, Node.js, and Go ([#39](https://github.com/rimelabs/rime-sdk/issues/39)) ([79977ef](https://github.com/rimelabs/rime-sdk/commit/79977ef019bc474d799881e60223c6868af104d0))


### Bug Fixes

* **deps:** bump google.golang.org/protobuf in /go ([#29](https://github.com/rimelabs/rime-sdk/issues/29)) ([641acca](https://github.com/rimelabs/rime-sdk/commit/641acca528ff56223dbf68b17a2a918edccea06f))

## [0.1.0-alpha.4](https://github.com/rimelabs/rime-sdk/compare/go/v0.1.0-alpha.3...go/v0.1.0-alpha.4) (2026-10-09)


### Bug Fixes

* **go:** preserve context cause during stream cancellation ([#36](https://github.com/rimelabs/rime-sdk/issues/36)) ([d8617cf](https://github.com/rimelabs/rime-sdk/commit/d8617cf8c5858959dfdd9b9b3e1bedea80e0c863))

## [0.1.0-alpha.3](https://github.com/rimelabs/rime-sdk/compare/go/v0.1.0-alpha.2...go/v0.1.0-alpha.3) (2026-10-08)


### Bug Fixes

* **deps:** use versioned API packages across SDKs ([#34](https://github.com/rimelabs/rime-sdk/issues/34)) ([bde6ecb](https://github.com/rimelabs/rime-sdk/commit/bde6ecbb50028d9f920883d5c82732e3d14fb2ed))

## [0.1.0-alpha.2](https://github.com/rimelabs/rime-sdk/compare/go/v0.1.0-alpha.1...go/v0.1.0-alpha.2) (2026-10-08)


### Features

* add Go TTS SDK and public module releases ([#26](https://github.com/rimelabs/rime-sdk/issues/26)) ([dc03e89](https://github.com/rimelabs/rime-sdk/commit/dc03e8999797d9a3af84c512e9b774d6e4f8c770))

## 0.1.0-alpha.1

- Add Go TTS support for Coda and Mist v3.
- Support complete and incremental text, PCM and mu-law output, discovery,
  cancellation, deadlines, and service request IDs.
