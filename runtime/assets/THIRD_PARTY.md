# Third-party code in runtime/assets

## carfile-go (MIT)

`car-extract/src/codec/deepmap2.rs`, `car-extract/src/codec/lzvn.rs` and the `rle` function in
`car-extract/src/codec/mod.rs` are Rust ports of `codec/deepmap2/deepmap2.go`, `codec/lzvn/lzvn.go` and
`codec/rle/rle.go` from https://github.com/devcxm/carfile-go
at commit fd018181f5efda6ef6fdd4f2d26c8085451e143c. They are derived works, not clean-room code.
The field names in `car-extract/src/car.rs` also follow that project's `docs/assets-car-format.md`.

```
MIT License

Copyright (c) 2026 devcxm

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Same repository

`car-extract/src/bom.rs` and the CSI/BOM writing in `car-extract/src/writer.rs` are adapted from
`crates/macbox-publish/src/car.rs` (this repository, MIT OR Apache-2.0).

## Crates

lzfse_rust, png, flate2, serde, serde_json, sha2 (crates.io, MIT/Apache-2.0).
