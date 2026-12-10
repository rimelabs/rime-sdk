# TypeScript examples

From the repository root:

```sh
npm ci
npm --prefix typescript run build
export RIME_API_KEY="your-api-key"
npm --prefix typescript/examples run tts:save
```

The npm workspace links `@rimelabs/sdk` to the local TypeScript package. Rebuild
after changes to SDK source. See the [example guide](../../docs/examples.md) for
playback and Prism configuration.

These examples require `@rimelabs/sdk>=0.1.0-alpha.20`, which includes
append-fragment STT, the Prism runner, and tool fillers. To use the published
package, copy this whole directory outside the repository:

```sh
cd path/to/copied-examples
npm install
npm run check
npm run tts:save
```

For recorded Prism input, pass `-- --input /absolute/path/to/recording.wav` after
the npm script name. The recording must be mono PCM16 at 16 kHz. The default
fixture is only available inside the repository. Copied examples need a published
SDK version that meets the requirement in `package.json`.

`npm run prism:greeting` needs the next SDK release and a Prism release that
takes `greeting` and `silencePrompts`. It sends no audio, so Prism greets you,
speaks two silence prompts 15 seconds apart, and ends the call.

The example tests use repository test helpers and fixtures. Run them inside the
repository with `npm test --workspace rime-sdk-examples`.
