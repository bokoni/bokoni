// Builds the Mentue interpreter for WebAssembly (`playground/wasm`) and copies it into
// `src/generated/`, where the worker imports it.

import { $ } from "bun";

const crate = new URL("../../wasm/", import.meta.url).pathname;
await $`cargo build --release --target wasm32-unknown-unknown`.cwd(crate);

const built = Bun.file(`${crate}target/wasm32-unknown-unknown/release/mentue_playground.wasm`);
await Bun.write(new URL("../src/generated/mentue.wasm", import.meta.url), built);
console.log(`mentue.wasm: ${Math.round(built.size / 1024)} KB`);
