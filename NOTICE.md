# Third-party code

- **Cycles 5.3.0** (Apache-2.0, Blender Foundation), used unmodified as a library. The licences of Cycles and
  of the libraries it needs are in the `license` folder of the installed program.
- Rust crates: their licences are listed in `license/rust-crates.txt`.

The original AgX OpenColorIO configuration (EaryChow/AgX, sobotka/AgX) is **not** included: no licence could
be verified at its source. The built-in AgX view is an own formula fitted to measured output, see
`crates/scene/src/agx.rs`. The original file is only used if the user configures a path to it.
