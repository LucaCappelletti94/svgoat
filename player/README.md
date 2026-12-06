# Scene player

[![WebAssembly](https://img.shields.io/badge/target-WebAssembly-blue)](https://webassembly.org/)

Build with `bash player/build.sh OUT_DIR` and serve that directory over HTTP. Load a trusted playlist through `?playlist=URL`, or place `playlist.json` beside `index.html`. Scene markup is inserted inline and must come from a trusted source.

Play, pause, step or select a scene. Mismatched joins show their differences and cross-fade for 500 ms. A camera or reframe entry plays its camera moves, and the fades of a dissolve, before the scene it enters. Reduced-motion mode uses static frames and manual stepping.

Generate sample data with `cargo run --release --example playlist -- OUT_DIR/playlist.json`. An optional `storyboard.svg` provides the no-script fallback.
