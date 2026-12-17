# Changelog

## [0.1.0-alpha.36](https://github.com/rimelabs/rime-sdk/compare/python-v0.1.0-alpha.35...python-v0.1.0-alpha.36) (2026-12-17)


### Documentation

* drop the stale next-release notes and say where the delegation conflict code is ([#170](https://github.com/rimelabs/rime-sdk/issues/170)) ([ad151b2](https://github.com/rimelabs/rime-sdk/commit/ad151b2cb2d510e39568328de4439edd4dffa566))

## [0.1.0-alpha.35](https://github.com/rimelabs/rime-sdk/compare/python-v0.1.0-alpha.34...python-v0.1.0-alpha.35) (2026-12-17)


### Features

* add Prism client delegation across SDKs ([#158](https://github.com/rimelabs/rime-sdk/issues/158)) ([960636d](https://github.com/rimelabs/rime-sdk/commit/960636d1aaedfc51b1e3bc54ae4567012b0c84b8))
* add Prism session language across SDKs ([#157](https://github.com/rimelabs/rime-sdk/issues/157)) ([8e83440](https://github.com/rimelabs/rime-sdk/commit/8e83440af93321ca23ea7a6383dcbbad4a0db5a6))
* send the words the caller heard with an interrupted playback report ([#145](https://github.com/rimelabs/rime-sdk/issues/145)) ([72d3e6c](https://github.com/rimelabs/rime-sdk/commit/72d3e6c604ca52c52c6f3b107357d1526fbfbc1d))
* take and send G.711 mu-law in Prism sessions across SDKs ([#159](https://github.com/rimelabs/rime-sdk/issues/159)) ([9aa90f9](https://github.com/rimelabs/rime-sdk/commit/9aa90f9c24109c4d50f11098c0ad004abf8f7edd))


### Bug Fixes

* **deps:** bump rime-api from 0.4.0 to 0.6.0 in every SDK ([#164](https://github.com/rimelabs/rime-sdk/issues/164)) ([587713f](https://github.com/rimelabs/rime-sdk/commit/587713f030ea6919698d15e652924ce54850d13e))
* refuse misspelled delegation fields in TypeScript and correct the delegation docs ([#168](https://github.com/rimelabs/rime-sdk/issues/168)) ([dbd5860](https://github.com/rimelabs/rime-sdk/commit/dbd5860a7e211f80eb7c4d1cc8f1425fb1b52d77))
* refuse mu-law in speech-to-text before checking its rate, and correct the mu-law docs ([#169](https://github.com/rimelabs/rime-sdk/issues/169)) ([390089c](https://github.com/rimelabs/rime-sdk/commit/390089cc91ea4bdf519f316841ffa1ef893dcf59))


### Documentation

* describe the history Prism lists while a reply runs ([#144](https://github.com/rimelabs/rime-sdk/issues/144)) ([b1d718d](https://github.com/rimelabs/rime-sdk/commit/b1d718dd37cc23c5c94b7d71072ef9473ea26c0a))
* **examples:** use Coda's server default lookahead in coda_ws ([#163](https://github.com/rimelabs/rime-sdk/issues/163)) ([307d259](https://github.com/rimelabs/rime-sdk/commit/307d259ed213533626f6505a48f5c0075f5e374e))
* require the new SDK releases in the examples and drop stale release notes ([#161](https://github.com/rimelabs/rime-sdk/issues/161)) ([71b9024](https://github.com/rimelabs/rime-sdk/commit/71b9024e61f879286f104dec6639c03b6a75861f))

## [0.1.0-alpha.34](https://github.com/rimelabs/rime-sdk/compare/python-v0.1.0-alpha.33...python-v0.1.0-alpha.34) (2026-12-16)


### Features

* add Prism barge-in opener and empty reply settings across SDKs ([#156](https://github.com/rimelabs/rime-sdk/issues/156)) ([d9af31d](https://github.com/rimelabs/rime-sdk/commit/d9af31d611cfa4b8f749e3fc32c939f27e75560f))
* add Prism greeting, silence prompts and say across SDKs ([#155](https://github.com/rimelabs/rime-sdk/issues/155)) ([895a31f](https://github.com/rimelabs/rime-sdk/commit/895a31f09cf3ff3252b7fdd64f69a632f41fd902))
* **realtime:** let a Prism session set its reasoning effort ([#143](https://github.com/rimelabs/rime-sdk/issues/143)) ([8804fb8](https://github.com/rimelabs/rime-sdk/commit/8804fb88ea1851d82f571055dc7821ef7cd8c34f))


### Documentation

* say which API additions are not breaking changes ([#149](https://github.com/rimelabs/rime-sdk/issues/149)) ([2ae520f](https://github.com/rimelabs/rime-sdk/commit/2ae520fef11c699556917f85dbe34ed3da6be9f3))

## [0.1.0-alpha.33](https://github.com/rimelabs/rime-sdk/compare/python-v0.1.0-alpha.32...python-v0.1.0-alpha.33) (2026-12-03)


### ⚠ BREAKING CHANGES

* Python, TypeScript, and Go only; Rust needs no changes. Python and TypeScript: SpeechEndReason gains "client_commit"; exhaustive handling of it needs a new case. Go: RealtimeConnectOptions and SessionInfo gain ClientEndsTurns; use keyed struct literals.

### Features

* add Prism context terms and custom lexicon across SDKs ([#140](https://github.com/rimelabs/rime-sdk/issues/140)) ([4b604f1](https://github.com/rimelabs/rime-sdk/commit/4b604f1e49dc5bc7d6772c757ae9c7542ffa7d90))
* support client-ended turns in Prism sessions ([#135](https://github.com/rimelabs/rime-sdk/issues/135)) ([bfa696c](https://github.com/rimelabs/rime-sdk/commit/bfa696c7a60891602e41c3c609a1f9b99b427002))


### Documentation

* update STT language catalog and decode cadence for STT v2.2 ([#147](https://github.com/rimelabs/rime-sdk/issues/147)) ([a7785e1](https://github.com/rimelabs/rime-sdk/commit/a7785e185d322972daabf6720db0a760e77e3f0e))

## [0.1.0-alpha.32](https://github.com/rimelabs/rime-sdk/compare/python-v0.1.0-alpha.31...python-v0.1.0-alpha.32) (2026-11-17)


### ⚠ BREAKING CHANGES

* Rust and Go only; Python and TypeScript need no changes. Rust: SessionEvent, SessionInfo, RealtimeFault, RealtimeIdleTimeout, ReviewRequest, ResponseUsage, ResponseTruncation, and RealtimeEvent variants with named fields are non-exhaustive; build them with the new constructors instead of struct literals, and add `..` to patterns that list every field. Go: use keyed SpeechStopped struct literals.

### Features

* report Prism's turn minimum silence and catch up the protocol fixture ([#136](https://github.com/rimelabs/rime-sdk/issues/136)) ([09f0322](https://github.com/rimelabs/rime-sdk/commit/09f03225fb37a7615ba016d1200b1fe2f549f972))

## [0.1.0-alpha.31](https://github.com/rimelabs/rime-sdk/compare/python-v0.1.0-alpha.30...python-v0.1.0-alpha.31) (2026-11-13)


### ⚠ BREAKING CHANGES

* Config gains EnableTTSKeepalive. Replace positional Config literals with keyed fields, such as Config{APIKey: key, Model: "mistv3"}. HTTP/2 keepalive remains disabled by default; set EnableTTSKeepalive: true for the hosted Coda and Mist connections to opt in.
* distinguish billing refusals from authentication failures ([#130](https://github.com/rimelabs/rime-sdk/issues/130))

### Features

* add opt-in TTS keepalive across SDKs ([#134](https://github.com/rimelabs/rime-sdk/issues/134)) ([586a747](https://github.com/rimelabs/rime-sdk/commit/586a7471fb5c621117351e1bfdff99c9998e2599))


### Bug Fixes

* distinguish billing refusals from authentication failures ([#130](https://github.com/rimelabs/rime-sdk/issues/130)) ([8a4dd0c](https://github.com/rimelabs/rime-sdk/commit/8a4dd0cf5b2dd592320dca10634eca7e6ab0e1bd))

## [0.1.0-alpha.30](https://github.com/rimelabs/rime-sdk/compare/python-v0.1.0-alpha.29...python-v0.1.0-alpha.30) (2026-11-12)


### ⚠ BREAKING CHANGES

* Rust public structs and transcript event variants have new fields. Update explicit literals and exhaustive field patterns as documented in rust/README.md. Go callers must replace positional public struct literals with keyed fields. Full new-image end-to-end validation remains pending.

### Features

* add Prism settings and speech review callbacks ([#131](https://github.com/rimelabs/rime-sdk/issues/131)) ([107e5ce](https://github.com/rimelabs/rime-sdk/commit/107e5cee69d45f3ffe01d7e322d28993f95f819b))

## [0.1.0-alpha.29](https://github.com/rimelabs/rime-sdk/compare/python-v0.1.0-alpha.28...python-v0.1.0-alpha.29) (2026-11-03)


### Features

* support Coda timestamps across SDKs ([#126](https://github.com/rimelabs/rime-sdk/issues/126)) ([d7c2e3c](https://github.com/rimelabs/rime-sdk/commit/d7c2e3c0f909244633566f5c2f7a2ec9d0adf74c))

## [0.1.0-alpha.28](https://github.com/rimelabs/rime-sdk/compare/python-v0.1.0-alpha.27...python-v0.1.0-alpha.28) (2026-11-01)


### Features

* add realtime response holds across SDKs ([#121](https://github.com/rimelabs/rime-sdk/issues/121)) ([4729933](https://github.com/rimelabs/rime-sdk/commit/4729933648e7c55eaff83556577d0b52046afa6f))

## [0.1.0-alpha.27](https://github.com/rimelabs/rime-sdk/compare/python-v0.1.0-alpha.26...python-v0.1.0-alpha.27) (2026-10-30)


### Bug Fixes

* **realtime:** retain response references for pending tools and playback ([d4f1c35](https://github.com/rimelabs/rime-sdk/commit/d4f1c3537a3fc62c7f8a71bac4aef8ebb93b02e0))

## [0.1.0-alpha.26](https://github.com/rimelabs/rime-sdk/compare/python-v0.1.0-alpha.25...python-v0.1.0-alpha.26) (2026-10-30)


### Features

* expose realtime connection diagnostics across SDKs ([#116](https://github.com/rimelabs/rime-sdk/issues/116)) ([da50cf4](https://github.com/rimelabs/rime-sdk/commit/da50cf41b0ca4631c0c71e48ef31cd207ab5e713))

## [0.1.0-alpha.25](https://github.com/rimelabs/rime-sdk/compare/python-v0.1.0-alpha.24...python-v0.1.0-alpha.25) (2026-10-28)


### Features

* expose Prism reply labels and response data ([#114](https://github.com/rimelabs/rime-sdk/issues/114)) ([4a303a1](https://github.com/rimelabs/rime-sdk/commit/4a303a1b545019dea389f30d0c696e8f7e6cc6b1))

## [0.1.0-alpha.24](https://github.com/rimelabs/rime-sdk/compare/python-v0.1.0-alpha.23...python-v0.1.0-alpha.24) (2026-10-27)


### ⚠ BREAKING CHANGES

* Python and TypeScript SessionEvent payload unions now include ItemTruncated. Update exhaustive event handlers to accept ItemTruncated or the item.truncated kind. Handle unavailable retained text separately from an empty string. Rust's event enum remains non-exhaustive.

### Features

* expose realtime truncation events and summaries ([#112](https://github.com/rimelabs/rime-sdk/issues/112)) ([15d6802](https://github.com/rimelabs/rime-sdk/commit/15d6802f71c849ce08b1d0b46e78bd44d5dfc3b7))

## [0.1.0-alpha.23](https://github.com/rimelabs/rime-sdk/compare/python-v0.1.0-alpha.22...python-v0.1.0-alpha.23) (2026-10-27)


### Bug Fixes

* preserve Prism handshake error categories and diagnostics ([#110](https://github.com/rimelabs/rime-sdk/issues/110)) ([75568b2](https://github.com/rimelabs/rime-sdk/commit/75568b278afddd265a0a4f2c26c716ccb6b29514))

## [0.1.0-alpha.22](https://github.com/rimelabs/rime-sdk/compare/python-v0.1.0-alpha.21...python-v0.1.0-alpha.22) (2026-10-24)


### ⚠ BREAKING CHANGES

* Rust SessionInfo struct literals must add truncation: None. The optional field reports the policy published by the server.
* Go Prism service faults now match ErrRealtime instead of ErrStream. Rust service faults now use ErrorKind::Realtime instead of Stream. Keep fault inspection for code, scope, and retry classification.

### Features

* add Prism conversation history operations ([#108](https://github.com/rimelabs/rime-sdk/issues/108)) ([1f33051](https://github.com/rimelabs/rime-sdk/commit/1f330517163cd521bd03321a0728295f84da0316))
* add Prism history truncation controls ([#109](https://github.com/rimelabs/rime-sdk/issues/109)) ([b8b1aa1](https://github.com/rimelabs/rime-sdk/commit/b8b1aa172e69df650bfeda274bb91329f7e5bc52))


### Bug Fixes

* distinguish Prism faults and correct SDK release guidance ([#102](https://github.com/rimelabs/rime-sdk/issues/102)) ([b152abb](https://github.com/rimelabs/rime-sdk/commit/b152abb1ac4e5dabb92e747c04a6bc70aa72b60e))

## [0.1.0-alpha.21](https://github.com/rimelabs/rime-sdk/compare/python-v0.1.0-alpha.20...python-v0.1.0-alpha.21) (2026-10-23)


### ⚠ BREAKING CHANGES

* Rust RealtimeSession::info returns an owned SessionInfo snapshot instead of a reference so cloned handles can read current settings.

### Features

* expose Prism error retry classification ([#99](https://github.com/rimelabs/rime-sdk/issues/99)) ([c04309c](https://github.com/rimelabs/rime-sdk/commit/c04309c174c2eed82df3b676581c45cab2a95db6))
* **realtime:** request ids, reply labels, and the items a reply answers ([#95](https://github.com/rimelabs/rime-sdk/issues/95)) ([f33950b](https://github.com/rimelabs/rime-sdk/commit/f33950b2d0fdb960f4701c1a1ec208c0d539d5ec))
* support mid-session Prism settings updates in all SDKs ([#101](https://github.com/rimelabs/rime-sdk/issues/101)) ([83f5347](https://github.com/rimelabs/rime-sdk/commit/83f534761418217292fbbce8dbdc47454ad5ddb8))

## [0.1.0-alpha.20](https://github.com/rimelabs/rime-sdk/compare/python-v0.1.0-alpha.19...python-v0.1.0-alpha.20) (2026-10-22)


### Features

* add Prism tool filler controls for Python and TypeScript ([#93](https://github.com/rimelabs/rime-sdk/issues/93)) ([c6d1344](https://github.com/rimelabs/rime-sdk/commit/c6d13445b565cf62b4dd0e7e630c4b86182d6a82))
* **realtime:** report what ended the user's turn ([#92](https://github.com/rimelabs/rime-sdk/issues/92)) ([88eb9f2](https://github.com/rimelabs/rime-sdk/commit/88eb9f20d9c9943a67b809452493cc27744b794e))

## [0.1.0-alpha.19](https://github.com/rimelabs/rime-sdk/compare/python-v0.1.0-alpha.18...python-v0.1.0-alpha.19) (2026-10-21)


### Features

* add realtime conversation runners ([#89](https://github.com/rimelabs/rime-sdk/issues/89)) ([5447be7](https://github.com/rimelabs/rime-sdk/commit/5447be7713896ac8f68191cc957d82c58228296c))

## [0.1.0-alpha.18](https://github.com/rimelabs/rime-sdk/compare/python-v0.1.0-alpha.17...python-v0.1.0-alpha.18) (2026-10-21)


### ⚠ BREAKING CHANGES

* Rust TranscriptionUpdate and TypeScript TranscriptionUpdate include Delta/delta; exhaustive handlers must handle the new variant.

### Features

* add append-fragment STT streaming across SDKs ([369f04d](https://github.com/rimelabs/rime-sdk/commit/369f04dadfea9d3d8593d14283d64e3a1f36e4d1))
* default realtime connections to public Prism and add optional turn timing controls ([#86](https://github.com/rimelabs/rime-sdk/issues/86)) ([0e07f68](https://github.com/rimelabs/rime-sdk/commit/0e07f6852bf0cefb60b8a42c48c2b76f95ac2362))

## [0.1.0-alpha.17](https://github.com/rimelabs/rime-sdk/compare/python-v0.1.0-alpha.16...python-v0.1.0-alpha.17) (2026-10-19)


### Features

* **python:** accept timedelta timeouts for STT and TTS ([#81](https://github.com/rimelabs/rime-sdk/issues/81)) ([f74ce18](https://github.com/rimelabs/rime-sdk/commit/f74ce182d7c20444cf2ed4879eae5201acc6a50b))


### Bug Fixes

* **examples:** use model-specific WebSocket endpoints ([#64](https://github.com/rimelabs/rime-sdk/issues/64)) ([5f6d5aa](https://github.com/rimelabs/rime-sdk/commit/5f6d5aa7d532142b4de9503bf38dd847f28af197))

## [0.1.0-alpha.16](https://github.com/rimelabs/rime-sdk/compare/python-v0.1.0-alpha.15...python-v0.1.0-alpha.16) (2026-10-16)


### Features

* add unary STT transcription to all SDKs ([#80](https://github.com/rimelabs/rime-sdk/issues/80)) ([39427eb](https://github.com/rimelabs/rime-sdk/commit/39427eba7738e4f2fe0514a2cddaa219137dcc4d))

## [0.1.0-alpha.15](https://github.com/rimelabs/rime-sdk/compare/python-v0.1.0-alpha.14...python-v0.1.0-alpha.15) (2026-10-16)


### Features

* **realtime:** expose Prism's speech hint ([#73](https://github.com/rimelabs/rime-sdk/issues/73)) ([cb7187d](https://github.com/rimelabs/rime-sdk/commit/cb7187d687c2210332fee704d43ac9ba45c760ea))


### Bug Fixes

* **python:** handle metadata across supported gRPC versions ([#77](https://github.com/rimelabs/rime-sdk/issues/77)) ([685103a](https://github.com/rimelabs/rime-sdk/commit/685103a6e2eaa9ab4864d00d0955527e30ac8bb2))

## [0.1.0-alpha.14](https://github.com/rimelabs/rime-sdk/compare/python-v0.1.0-alpha.13...python-v0.1.0-alpha.14) (2026-10-13)


### Bug Fixes

* **realtime:** align Prism protocol names and contract fixtures ([#68](https://github.com/rimelabs/rime-sdk/issues/68)) ([806d8a4](https://github.com/rimelabs/rime-sdk/commit/806d8a4811f0baf6b220487dfc6ccd21cfe8ea18))

## [0.1.0-alpha.13](https://github.com/rimelabs/rime-sdk/compare/python-v0.1.0-alpha.12...python-v0.1.0-alpha.13) (2026-10-12)


### Features

* **tts:** add sample rates, time-scale control, and buffered audio output ([1856d0d](https://github.com/rimelabs/rime-sdk/commit/1856d0d6c00a46d7917b61d73bc7f2a8526c8bb0))

## [0.1.0-alpha.12](https://github.com/rimelabs/rime-sdk/compare/python-v0.1.0-alpha.11...python-v0.1.0-alpha.12) (2026-10-11)


### Bug Fixes

* **tts:** remove complete-text synthesis option ([#61](https://github.com/rimelabs/rime-sdk/issues/61)) ([4e3c133](https://github.com/rimelabs/rime-sdk/commit/4e3c1338dc9b129a0201a462f12fb414eeb520d1))

## [0.1.0-alpha.11](https://github.com/rimelabs/rime-sdk/compare/python-v0.1.0-alpha.10...python-v0.1.0-alpha.11) (2026-10-10)


### ⚠ BREAKING CHANGES

* Use synthesize for complete text and stream for incremental text in all SDKs. Go StreamSource becomes Stream. Rust synthesis moves under Client::tts(). Both methods return streaming audio.

### Features

* align TTS APIs and SDK example workflows ([#49](https://github.com/rimelabs/rime-sdk/issues/49)) ([bc2be77](https://github.com/rimelabs/rime-sdk/commit/bc2be779f7a845d51850fbe068a4cf6d95eab666))


### Bug Fixes

* **deps:** bump rime-api from 0.3.0 to 0.4.0 in /python ([#55](https://github.com/rimelabs/rime-sdk/issues/55)) ([f4c1bbe](https://github.com/rimelabs/rime-sdk/commit/f4c1bbe68f0f81486f09d6857c96d89b6db6905f))

## [0.1.0-alpha.10](https://github.com/rimelabs/rime-sdk/compare/python-v0.1.0-alpha.9...python-v0.1.0-alpha.10) (2026-10-09)


### Features

* add streaming STT to Python, Node.js, and Go ([#39](https://github.com/rimelabs/rime-sdk/issues/39)) ([79977ef](https://github.com/rimelabs/rime-sdk/commit/79977ef019bc474d799881e60223c6868af104d0))

## [0.1.0-alpha.9](https://github.com/rimelabs/rime-sdk/compare/python-v0.1.0-alpha.8...python-v0.1.0-alpha.9) (2026-10-08)


### Bug Fixes

* **deps:** bump rime-api from 0.1.0 to 0.2.0 in /python ([#32](https://github.com/rimelabs/rime-sdk/issues/32)) ([85cc364](https://github.com/rimelabs/rime-sdk/commit/85cc364d02a42b4940148d6a7126cc7fa62de8d7))
* **deps:** use versioned API packages across SDKs ([#34](https://github.com/rimelabs/rime-sdk/issues/34)) ([bde6ecb](https://github.com/rimelabs/rime-sdk/commit/bde6ecbb50028d9f920883d5c82732e3d14fb2ed))

## [0.1.0-alpha.8](https://github.com/rimelabs/rime-sdk/compare/python-v0.1.0-alpha.7...python-v0.1.0-alpha.8) (2026-10-08)


### Bug Fixes

* make package quickstarts usable without repository access ([#24](https://github.com/rimelabs/rime-sdk/issues/24)) ([3a30b83](https://github.com/rimelabs/rime-sdk/commit/3a30b83ecaad1740c84d1e8c005520522cf56d26))

## [0.1.0-alpha.7](https://github.com/rimelabs/rime-sdk/compare/python-v0.1.0-alpha.6...python-v0.1.0-alpha.7) (2026-10-08)


### Features

* add voice examples and automate example dependency updates ([#22](https://github.com/rimelabs/rime-sdk/issues/22)) ([dea7044](https://github.com/rimelabs/rime-sdk/commit/dea7044831058ebee9ae536e8d822a4d7fabbd3d))

## [0.1.0-alpha.6](https://github.com/rimelabs/rime-sdk/compare/python-v0.1.0-alpha.5...python-v0.1.0-alpha.6) (2026-10-07)


### Features

* add Prism realtime support to Python and TypeScript ([#18](https://github.com/rimelabs/rime-sdk/issues/18)) ([af56a96](https://github.com/rimelabs/rime-sdk/commit/af56a96f909b53ca1818b3cbc942f8d0812092ea))

## [0.1.0-alpha.5](https://github.com/rimelabs/rime-sdk/compare/python-v0.1.0-alpha.4...python-v0.1.0-alpha.5) (2026-09-29)


### Bug Fixes

* support API 0.1.0 in Python and TypeScript SDKs ([#16](https://github.com/rimelabs/rime-sdk/issues/16)) ([af0f646](https://github.com/rimelabs/rime-sdk/commit/af0f6467ffe662673e13a4f943351d4c8b88e0fa))

## [0.1.0-alpha.4](https://github.com/rimelabs/rime-sdk/compare/python-v0.1.0-alpha.3...python-v0.1.0-alpha.4) (2026-09-28)


### Bug Fixes

* **deps:** bump rime-api from 0.0.1 to 0.0.2 in /python ([dbc93aa](https://github.com/rimelabs/rime-sdk/commit/dbc93aa861bc929064f397a443ee7741e6ba7a33))

## [0.1.0-alpha.3](https://github.com/rimelabs/rime-sdk/compare/python-v0.1.0-alpha.2...python-v0.1.0-alpha.3) (2026-09-28)


### Bug Fixes

* match ITU mu-law quantization for negative PCM ([#10](https://github.com/rimelabs/rime-sdk/issues/10)) ([e03dcb3](https://github.com/rimelabs/rime-sdk/commit/e03dcb3424cab5a9b7d6bc9b1c37b3b72540e3a6))

## [0.1.0a2](https://github.com/rimelabs/rime-sdk/compare/python-v0.1.0a1...python-v0.1.0-alpha.2) (2026-09-28)

- Add `model="mistv3"` for Mist v3 speech, voice discovery, and language discovery.
  The model selects its standard endpoint and default voice. Custom endpoints
  retain the model's default voice. Coda remains the default model.
- Reorganize the usage guide around examples and option tables. Clarify audio
  output, timeout defaults, error handling, and cancellation.

## 0.1.0a1

Initial public alpha for Python 3.11 and later:

- Stream Coda speech from a string or an async text source with API-key authentication.
- Discover voices and languages, and select a custom deployment endpoint.
- Receive raw 24 kHz PCM or 8 kHz mu-law audio with sentence buffering.
- Set operation deadlines, cancel streams, and handle typed errors with request IDs.
- Preserve original Unicode text during sentence detection.
- Report server errors even when no audio metadata arrives or input writes fail.
