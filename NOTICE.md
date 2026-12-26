# Third-party code

- **Cycles 5.3.0** (Apache-2.0, Blender Foundation), used unmodified as a library: `license/cycles/`.
- Libraries that Cycles needs, with versions, copyright and licence texts: `license/libraries.md`. OpenVDB is under
  MPL-2.0; its source is at https://github.com/AcademySoftwareFoundation/openvdb (tag v13.0.0).
- **NVIDIA OptiX SDK 9.0** headers were used to build the files in `lib/kernel_optix*`: `license/nvidia-optix-sdk.txt`.
  That agreement has conditions for passing the program on, and asks for notice to NVIDIA before commercial use.
- **Microsoft Visual C++ runtime** (`msvcp140*.dll`, `vcruntime140*.dll`), redistributable files of Visual Studio.
- Rust crates and standard library: `license/rust-crates.txt`, `license/rust-standard-library.html`.

The original AgX OpenColorIO configuration (EaryChow/AgX, sobotka/AgX) is **not** included: no licence could
be verified at its source. The built-in AgX view is an own formula fitted to measured output, see
`crates/scene/src/agx.rs` in the source. The original file is only used if the user configures a path to it.
