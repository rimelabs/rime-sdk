# Changelog

## [0.1.0-alpha.24](https://github.com/rimelabs/rime-sdk/compare/rust-v0.1.0-alpha.23...rust-v0.1.0-alpha.24) (2026-12-29)


### Bug Fixes

* **deps:** bump bytes from 1.12.1 to 1.12.2 in /rust ([#173](https://github.com/rimelabs/rime-sdk/issues/173)) ([84d473c](https://github.com/rimelabs/rime-sdk/commit/84d473c8bea56c707017242fdc6f3b27d71f6ea2))
* **deps:** bump httpdate from 1.0.3 to 1.0.4 in /rust ([#181](https://github.com/rimelabs/rime-sdk/issues/181)) ([aaded91](https://github.com/rimelabs/rime-sdk/commit/aaded91111be838f9d588ff83b41145abdbb651d))
* **deps:** bump tokio-tungstenite from 0.28.0 to 0.30.0 in /rust ([#175](https://github.com/rimelabs/rime-sdk/issues/175)) ([af6c84d](https://github.com/rimelabs/rime-sdk/commit/af6c84d76a878822cb445cb537d069e5b35a1747))
* **deps:** bump tonic from 0.14.6 to 0.14.11 in /rust ([#178](https://github.com/rimelabs/rime-sdk/issues/178)) ([6eedd61](https://github.com/rimelabs/rime-sdk/commit/6eedd61c206be399fcd3efb3ac87bd6100e02bc8))

## [0.1.0-alpha.23](https://github.com/rimelabs/rime-sdk/compare/rust-v0.1.0-alpha.22...rust-v0.1.0-alpha.23) (2026-12-17)


### Features

* add Prism client delegation across SDKs ([#158](https://github.com/rimelabs/rime-sdk/issues/158)) ([960636d](https://github.com/rimelabs/rime-sdk/commit/960636d1aaedfc51b1e3bc54ae4567012b0c84b8))
* add Prism session language across SDKs ([#157](https://github.com/rimelabs/rime-sdk/issues/157)) ([8e83440](https://github.com/rimelabs/rime-sdk/commit/8e83440af93321ca23ea7a6383dcbbad4a0db5a6))
* send the words the caller heard with an interrupted playback report ([#145](https://github.com/rimelabs/rime-sdk/issues/145)) ([72d3e6c](https://github.com/rimelabs/rime-sdk/commit/72d3e6c604ca52c52c6f3b107357d1526fbfbc1d))
* take and send G.711 mu-law in Prism sessions across SDKs ([#159](https://github.com/rimelabs/rime-sdk/issues/159)) ([9aa90f9](https://github.com/rimelabs/rime-sdk/commit/9aa90f9c24109c4d50f11098c0ad004abf8f7edd))


### Bug Fixes

* **deps:** bump base64 from 0.22.1 to 0.23.1 in /rust ([#105](https://github.com/rimelabs/rime-sdk/issues/105)) ([d5d178d](https://github.com/rimelabs/rime-sdk/commit/d5d178d678c7373edbc6e49c7ed6cdeca437acfe))
* **deps:** bump rime-api from 0.4.0 to 0.6.0 in every SDK ([#164](https://github.com/rimelabs/rime-sdk/issues/164)) ([587713f](https://github.com/rimelabs/rime-sdk/commit/587713f030ea6919698d15e652924ce54850d13e))
* **deps:** bump serde_json from 1.0.151 to 1.0.154 in /rust ([#72](https://github.com/rimelabs/rime-sdk/issues/72)) ([5487983](https://github.com/rimelabs/rime-sdk/commit/5487983edf3049799fedb214aa427c07ac7e920b))
* **deps:** bump sha2 from 0.11.0 to 0.11.3 in /rust ([#75](https://github.com/rimelabs/rime-sdk/issues/75)) ([1e788dc](https://github.com/rimelabs/rime-sdk/commit/1e788dc6791682d875a1a12ac61717c4245178d4))
* **deps:** bump tokio from 1.53.2 to 1.53.3 in /rust ([#83](https://github.com/rimelabs/rime-sdk/issues/83)) ([4d7c958](https://github.com/rimelabs/rime-sdk/commit/4d7c958b1faf68483fe1c415b0e1d5bc6d0d26c1))
* **deps:** bump tokio-util from 0.7.19 to 0.7.20 in /rust ([#70](https://github.com/rimelabs/rime-sdk/issues/70)) ([efd63d2](https://github.com/rimelabs/rime-sdk/commit/efd63d28fd76e7e2f353be4f4caf4ef6667c797e))
* refuse misspelled delegation fields in TypeScript and correct the delegation docs ([#168](https://github.com/rimelabs/rime-sdk/issues/168)) ([dbd5860](https://github.com/rimelabs/rime-sdk/commit/dbd5860a7e211f80eb7c4d1cc8f1425fb1b52d77))
* refuse mu-law in speech-to-text before checking its rate, and correct the mu-law docs ([#169](https://github.com/rimelabs/rime-sdk/issues/169)) ([390089c](https://github.com/rimelabs/rime-sdk/commit/390089cc91ea4bdf519f316841ffa1ef893dcf59))

## [0.1.0-alpha.22](https://github.com/rimelabs/rime-sdk/compare/rust-v0.1.0-alpha.21...rust-v0.1.0-alpha.22) (2026-12-16)


### ⚠ BREAKING CHANGES

* **rust:** Rust only; Python, TypeScript, and Go need no changes. Rust code can no longer build AudioChunk, PcmFormat, PronunciationEntry, ToolDefinition, TurnDetection, TurnDetectionUpdate, RealtimeTimeouts, ReviewSettings, Transcription, WordTimestamp, TimestampStatus, TimestampResult, or the HistoryItem, PlaybackReport, and TranscriptionUpdate variants with literals. Use the constructors instead, such as AudioChunk::new(data, format), HistoryItem::message(role, text), PlaybackReport::finished(response, played, tail), and TurnDetection::default().with_interrupt_min_words(2). Add `..` to patterns on HistoryItem, PlaybackReport, and TranscriptionUpdate variants, and a wildcard arm to matches on any public enum, such as TranscriptionUpdate, PrismFiller, Truncation, ReviewDecision, HistoryRole, and TranscriptionMode.

### Features

* add Prism barge-in opener and empty reply settings across SDKs ([#156](https://github.com/rimelabs/rime-sdk/issues/156)) ([d9af31d](https://github.com/rimelabs/rime-sdk/commit/d9af31d611cfa4b8f749e3fc32c939f27e75560f))
* add Prism greeting, silence prompts and say across SDKs ([#155](https://github.com/rimelabs/rime-sdk/issues/155)) ([895a31f](https://github.com/rimelabs/rime-sdk/commit/895a31f09cf3ff3252b7fdd64f69a632f41fd902))
* **realtime:** let a Prism session set its reasoning effort ([#143](https://github.com/rimelabs/rime-sdk/issues/143)) ([8804fb8](https://github.com/rimelabs/rime-sdk/commit/8804fb88ea1851d82f571055dc7821ef7cd8c34f))
* **rust:** make every public struct and enum non-exhaustive ([#150](https://github.com/rimelabs/rime-sdk/issues/150)) ([b15f085](https://github.com/rimelabs/rime-sdk/commit/b15f0857020901a580b2dc9538e77d10e9a8b509))

## [0.1.0-alpha.21](https://github.com/rimelabs/rime-sdk/compare/rust-v0.1.0-alpha.20...rust-v0.1.0-alpha.21) (2026-12-03)


### Features

* add Prism context terms and custom lexicon across SDKs ([#140](https://github.com/rimelabs/rime-sdk/issues/140)) ([4b604f1](https://github.com/rimelabs/rime-sdk/commit/4b604f1e49dc5bc7d6772c757ae9c7542ffa7d90))
* support client-ended turns in Prism sessions ([#135](https://github.com/rimelabs/rime-sdk/issues/135)) ([bfa696c](https://github.com/rimelabs/rime-sdk/commit/bfa696c7a60891602e41c3c609a1f9b99b427002))


### Bug Fixes

* **examples:** keep the Rust and Go recorded Prism examples sending silence until the reply ends ([#139](https://github.com/rimelabs/rime-sdk/issues/139)) ([f48c54e](https://github.com/rimelabs/rime-sdk/commit/f48c54e709bd91fed4ed179069789a5d0d01b187))

## [0.1.0-alpha.20](https://github.com/rimelabs/rime-sdk/compare/rust-v0.1.0-alpha.19...rust-v0.1.0-alpha.20) (2026-11-17)


### ⚠ BREAKING CHANGES

* Rust and Go only; Python and TypeScript need no changes. Rust: SessionEvent, SessionInfo, RealtimeFault, RealtimeIdleTimeout, ReviewRequest, ResponseUsage, ResponseTruncation, and RealtimeEvent variants with named fields are non-exhaustive; build them with the new constructors instead of struct literals, and add `..` to patterns that list every field. Go: use keyed SpeechStopped struct literals.

### Features

* report Prism's turn minimum silence and catch up the protocol fixture ([#136](https://github.com/rimelabs/rime-sdk/issues/136)) ([09f0322](https://github.com/rimelabs/rime-sdk/commit/09f03225fb37a7615ba016d1200b1fe2f549f972))

## [0.1.0-alpha.19](https://github.com/rimelabs/rime-sdk/compare/rust-v0.1.0-alpha.18...rust-v0.1.0-alpha.19) (2026-11-13)


### ⚠ BREAKING CHANGES

* Config gains EnableTTSKeepalive. Replace positional Config literals with keyed fields, such as Config{APIKey: key, Model: "mistv3"}. HTTP/2 keepalive remains disabled by default; set EnableTTSKeepalive: true for the hosted Coda and Mist connections to opt in.
* distinguish billing refusals from authentication failures ([#130](https://github.com/rimelabs/rime-sdk/issues/130))

### Features

* add opt-in TTS keepalive across SDKs ([#134](https://github.com/rimelabs/rime-sdk/issues/134)) ([586a747](https://github.com/rimelabs/rime-sdk/commit/586a7471fb5c621117351e1bfdff99c9998e2599))


### Bug Fixes

* distinguish billing refusals from authentication failures ([#130](https://github.com/rimelabs/rime-sdk/issues/130)) ([8a4dd0c](https://github.com/rimelabs/rime-sdk/commit/8a4dd0cf5b2dd592320dca10634eca7e6ab0e1bd))

## [0.1.0-alpha.18](https://github.com/rimelabs/rime-sdk/compare/rust-v0.1.0-alpha.17...rust-v0.1.0-alpha.18) (2026-11-12)


### ⚠ BREAKING CHANGES

* Rust public structs and transcript event variants have new fields. Update explicit literals and exhaustive field patterns as documented in rust/README.md. Go callers must replace positional public struct literals with keyed fields. Full new-image end-to-end validation remains pending.

### Features

* add Prism settings and speech review callbacks ([#131](https://github.com/rimelabs/rime-sdk/issues/131)) ([107e5ce](https://github.com/rimelabs/rime-sdk/commit/107e5cee69d45f3ffe01d7e322d28993f95f819b))

## [0.1.0-alpha.17](https://github.com/rimelabs/rime-sdk/compare/rust-v0.1.0-alpha.16...rust-v0.1.0-alpha.17) (2026-11-03)


### Features

* support Coda timestamps across SDKs ([#126](https://github.com/rimelabs/rime-sdk/issues/126)) ([d7c2e3c](https://github.com/rimelabs/rime-sdk/commit/d7c2e3c0f909244633566f5c2f7a2ec9d0adf74c))

## [0.1.0-alpha.16](https://github.com/rimelabs/rime-sdk/compare/rust-v0.1.0-alpha.15...rust-v0.1.0-alpha.16) (2026-11-01)


### Features

* add realtime response holds across SDKs ([#121](https://github.com/rimelabs/rime-sdk/issues/121)) ([4729933](https://github.com/rimelabs/rime-sdk/commit/4729933648e7c55eaff83556577d0b52046afa6f))

## [0.1.0-alpha.15](https://github.com/rimelabs/rime-sdk/compare/rust-v0.1.0-alpha.14...rust-v0.1.0-alpha.15) (2026-10-30)


### Features

* expose realtime connection diagnostics across SDKs ([#116](https://github.com/rimelabs/rime-sdk/issues/116)) ([da50cf4](https://github.com/rimelabs/rime-sdk/commit/da50cf41b0ca4631c0c71e48ef31cd207ab5e713))

## [0.1.0-alpha.14](https://github.com/rimelabs/rime-sdk/compare/rust-v0.1.0-alpha.13...rust-v0.1.0-alpha.14) (2026-10-28)


### Features

* expose Prism reply labels and response data ([#114](https://github.com/rimelabs/rime-sdk/issues/114)) ([4a303a1](https://github.com/rimelabs/rime-sdk/commit/4a303a1b545019dea389f30d0c696e8f7e6cc6b1))

## [0.1.0-alpha.13](https://github.com/rimelabs/rime-sdk/compare/rust-v0.1.0-alpha.12...rust-v0.1.0-alpha.13) (2026-10-27)


### ⚠ BREAKING CHANGES

* Python and TypeScript SessionEvent payload unions now include ItemTruncated. Update exhaustive event handlers to accept ItemTruncated or the item.truncated kind. Handle unavailable retained text separately from an empty string. Rust's event enum remains non-exhaustive.

### Features

* expose realtime truncation events and summaries ([#112](https://github.com/rimelabs/rime-sdk/issues/112)) ([15d6802](https://github.com/rimelabs/rime-sdk/commit/15d6802f71c849ce08b1d0b46e78bd44d5dfc3b7))

## [0.1.0-alpha.12](https://github.com/rimelabs/rime-sdk/compare/rust-v0.1.0-alpha.11...rust-v0.1.0-alpha.12) (2026-10-27)


### Bug Fixes

* preserve Prism handshake error categories and diagnostics ([#110](https://github.com/rimelabs/rime-sdk/issues/110)) ([75568b2](https://github.com/rimelabs/rime-sdk/commit/75568b278afddd265a0a4f2c26c716ccb6b29514))

## [0.1.0-alpha.11](https://github.com/rimelabs/rime-sdk/compare/rust-v0.1.0-alpha.10...rust-v0.1.0-alpha.11) (2026-10-24)


### ⚠ BREAKING CHANGES

* Rust SessionInfo struct literals must add truncation: None. The optional field reports the policy published by the server.
* Go Prism service faults now match ErrRealtime instead of ErrStream. Rust service faults now use ErrorKind::Realtime instead of Stream. Keep fault inspection for code, scope, and retry classification.

### Features

* add Prism conversation history operations ([#108](https://github.com/rimelabs/rime-sdk/issues/108)) ([1f33051](https://github.com/rimelabs/rime-sdk/commit/1f330517163cd521bd03321a0728295f84da0316))
* add Prism history truncation controls ([#109](https://github.com/rimelabs/rime-sdk/issues/109)) ([b8b1aa1](https://github.com/rimelabs/rime-sdk/commit/b8b1aa172e69df650bfeda274bb91329f7e5bc52))


### Bug Fixes

* distinguish Prism faults and correct SDK release guidance ([#102](https://github.com/rimelabs/rime-sdk/issues/102)) ([b152abb](https://github.com/rimelabs/rime-sdk/commit/b152abb1ac4e5dabb92e747c04a6bc70aa72b60e))

## [0.1.0-alpha.10](https://github.com/rimelabs/rime-sdk/compare/rust-v0.1.0-alpha.9...rust-v0.1.0-alpha.10) (2026-10-23)


### ⚠ BREAKING CHANGES

* Rust RealtimeSession::info returns an owned SessionInfo snapshot instead of a reference so cloned handles can read current settings.

### Features

* expose Prism error retry classification ([#99](https://github.com/rimelabs/rime-sdk/issues/99)) ([c04309c](https://github.com/rimelabs/rime-sdk/commit/c04309c174c2eed82df3b676581c45cab2a95db6))
* **realtime:** request ids, reply labels, and the items a reply answers ([#95](https://github.com/rimelabs/rime-sdk/issues/95)) ([f33950b](https://github.com/rimelabs/rime-sdk/commit/f33950b2d0fdb960f4701c1a1ec208c0d539d5ec))
* support mid-session Prism settings updates in all SDKs ([#101](https://github.com/rimelabs/rime-sdk/issues/101)) ([83f5347](https://github.com/rimelabs/rime-sdk/commit/83f534761418217292fbbce8dbdc47454ad5ddb8))

## [0.1.0-alpha.9](https://github.com/rimelabs/rime-sdk/compare/rust-v0.1.0-alpha.8...rust-v0.1.0-alpha.9) (2026-10-23)


### Features

* add Prism realtime support to Rust and Go ([#96](https://github.com/rimelabs/rime-sdk/issues/96)) ([ab5a360](https://github.com/rimelabs/rime-sdk/commit/ab5a3608280b83dd8d01b343bd9aee6a4e89adf7))

## [0.1.0-alpha.8](https://github.com/rimelabs/rime-sdk/compare/rust-v0.1.0-alpha.7...rust-v0.1.0-alpha.8) (2026-10-21)


### ⚠ BREAKING CHANGES

* Rust TranscriptionUpdate and TypeScript TranscriptionUpdate include Delta/delta; exhaustive handlers must handle the new variant.

### Features

* add append-fragment STT streaming across SDKs ([369f04d](https://github.com/rimelabs/rime-sdk/commit/369f04dadfea9d3d8593d14283d64e3a1f36e4d1))

## [0.1.0-alpha.7](https://github.com/rimelabs/rime-sdk/compare/rust-v0.1.0-alpha.6...rust-v0.1.0-alpha.7) (2026-10-16)


### Features

* add unary STT transcription to all SDKs ([#80](https://github.com/rimelabs/rime-sdk/issues/80)) ([39427eb](https://github.com/rimelabs/rime-sdk/commit/39427eba7738e4f2fe0514a2cddaa219137dcc4d))

## [0.1.0-alpha.6](https://github.com/rimelabs/rime-sdk/compare/rust-v0.1.0-alpha.5...rust-v0.1.0-alpha.6) (2026-10-12)


### Features

* **tts:** add sample rates, time-scale control, and buffered audio output ([1856d0d](https://github.com/rimelabs/rime-sdk/commit/1856d0d6c00a46d7917b61d73bc7f2a8526c8bb0))

## [0.1.0-alpha.5](https://github.com/rimelabs/rime-sdk/compare/rust-v0.1.0-alpha.4...rust-v0.1.0-alpha.5) (2026-10-11)


### Features

* **rust:** custom lexicons, pronunciation overrides, and MistV3 timestamps ([#60](https://github.com/rimelabs/rime-sdk/issues/60)) ([8dca518](https://github.com/rimelabs/rime-sdk/commit/8dca51829a8ca8a920d615b69e961ec7ed105cb7))

## [0.1.0-alpha.4](https://github.com/rimelabs/rime-sdk/compare/rust-v0.1.0-alpha.3...rust-v0.1.0-alpha.4) (2026-10-10)


### Features

* **rust:** add streaming speech recognition ([#58](https://github.com/rimelabs/rime-sdk/issues/58)) ([cccc66c](https://github.com/rimelabs/rime-sdk/commit/cccc66cd4555405b816275ccd8b0768f45bc1780))

## [0.1.0-alpha.3](https://github.com/rimelabs/rime-sdk/compare/rust-v0.1.0-alpha.2...rust-v0.1.0-alpha.3) (2026-10-10)


### ⚠ BREAKING CHANGES

* Use synthesize for complete text and stream for incremental text in all SDKs. Go StreamSource becomes Stream. Rust synthesis moves under Client::tts(). Both methods return streaming audio.

### Features

* align TTS APIs and SDK example workflows ([#49](https://github.com/rimelabs/rime-sdk/issues/49)) ([bc2be77](https://github.com/rimelabs/rime-sdk/commit/bc2be779f7a845d51850fbe068a4cf6d95eab666))


### Bug Fixes

* **deps:** bump rimelabs-api from 0.3.0 to 0.4.0 in /rust ([#52](https://github.com/rimelabs/rime-sdk/issues/52)) ([2141c1d](https://github.com/rimelabs/rime-sdk/commit/2141c1d1434edc584ac055241a4b50eb2f37f5c4))
* **deps:** bump sha2 from 0.10.9 to 0.11.0 in /rust ([#48](https://github.com/rimelabs/rime-sdk/issues/48)) ([db7976c](https://github.com/rimelabs/rime-sdk/commit/db7976c276a3a64999d8e1f608ff887c1adb5c5f))

## [0.1.0-alpha.2](https://github.com/rimelabs/rime-sdk/compare/rust-v0.1.0-alpha.1...rust-v0.1.0-alpha.2) (2026-10-10)


### Features

* add Rust streaming TTS SDK ([#44](https://github.com/rimelabs/rime-sdk/issues/44)) ([76cb112](https://github.com/rimelabs/rime-sdk/commit/76cb112e8f122145bb1e1fcffa2bffe927546f04))

## 0.1.0-alpha.1

- Add asynchronous Coda and Mist v3 TTS, voice and language discovery, and raw
  PCM24/mu-law8 audio streaming.
