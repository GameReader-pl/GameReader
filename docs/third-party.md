# Third-party code

GameReader's own code is under the [PolyForm Noncommercial License 1.0.0](../LICENSE).
That license does not apply to third-party components, which keep their own licenses.

| Component | Where | License |
| --- | --- | --- |
| [rapidfuzz-cpp](https://github.com/rapidfuzz/rapidfuzz-cpp), ported to Rust | `crates/gr-rapidfuzz` | MIT — see [LICENSE-MIT](../crates/gr-rapidfuzz/LICENSE-MIT) |
| [libopus](https://github.com/xiph/opus) | `modules/libopus` | BSD 3-Clause |
| [MNN](https://github.com/alibaba/MNN) | `modules/MNN` | Apache 2.0; its `3rd_party/` folder has its own licenses |
| [Sonic](https://github.com/waywardgeek/sonic), through `sonic-rs-sys` | Cargo dependency | Apache 2.0 (the Rust wrapper is MIT) |
| [PaddleOCR](https://github.com/PaddlePaddle/PaddleOCR) PP-OCRv6 models, converted to MNN | `resources/ocr-models` | Apache 2.0 |
| [Symphonia](https://github.com/pdeljanov/Symphonia) | Cargo dependency | MPL 2.0 |
| [Geist and Geist Mono](https://github.com/vercel/geist-font) fonts | npm dependency | SIL OFL 1.1 |
| [Lucide](https://lucide.dev) icons | npm dependency | ISC |
| [ksni](https://github.com/iovxw/ksni) (Linux tray) | Cargo dependency | Unlicense |

## Other dependencies

Direct dependencies are declared in the `Cargo.toml` files and `package.json`, and resolved
in `Cargo.lock` and `bun.lock`. `deny.toml` lists the licenses accepted for Rust
dependencies.

## Trademarks

Service logos in `static/` belong to their owners.
