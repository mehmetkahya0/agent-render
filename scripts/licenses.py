"""Writes licenses/libraries.md and licenses/rust-crates.txt.

usage: python licenses.py <Blender 5.3 license.md> <cargo metadata json> <rustup toolchain folder>
Cycles 5.3 uses the same prebuilt library set as Blender 5.3, whose list names version, copyright and licence.
"""
import json, pathlib, re, sys

out = pathlib.Path(__file__).parent.parent / "licenses"
# Libraries that are inside the DLLs of the package, linked or as separate files.
USED = """Aom|Blosc|Brotli|Cuda Wrangler|Deflate|DPC++|Embree|Emhash|Expat|Fmt|FreeType|HIP Extension Wrangler|Hiprt|Hwloc|
Imath|LibTIFF|libjpeg-turbo|libpng|LLVM|minizip-ng|oneAPI Level Zero|oneTBB|Open PGL|Open Shading Language|OpenColorIO|Openexr|
OpenImageDenoise|OpenImageIO|OpenJPEG|OpenJPH|OpenSubdiv|OpenVDB|Parallel Hashmap|Pugixml|Pystring|Robinmap|
Webp|Yamlcpp|Zlib|Zstd""".replace("\n", "").lower().split("|")
found = set()
text = pathlib.Path(sys.argv[1]).read_text(encoding="utf8")
parts = ["# Libraries in this package\n\nTaken from Blender 5.3's list, whose prebuilt libraries Cycles 5.3.0 uses.\n"]
for section in re.split(r"(?m)^## ", text)[1:]:
    rows, rest = [], []
    for line in section.split("\n")[1:]:
        if line.startswith("|"):
            name = re.sub(r"[\[\]]", "", line.split("|")[1].split("](")[0]).strip().lower()
            hit = next((u for u in USED if name == u or name.startswith(u + " library")), None)
            if hit:
                found.add(hit); rows.append(line)
        else:
            rest.append(line)
    if rows:
        parts.append("## " + section.split("\n")[0] + "\n\n| Library | Version | Copyright |\n| --- | --- | --- |\n"
                     + "\n".join(rows) + "\n" + "\n".join(rest).strip("\n") + "\n")
print("not in the list:", sorted(set(USED) - found))
(out / "libraries.md").write_text("\n".join(parts), encoding="utf8", newline="\n")

crates = [p for p in json.loads(pathlib.Path(sys.argv[2]).read_text(encoding="utf-8-sig"))["packages"] if p["source"]]
texts, lines = {}, ["Rust crates in agent-render.exe\n"]
for p in crates:
    folder = pathlib.Path(p["manifest_path"]).parent
    files = [f for f in sorted(folder.iterdir()) if f.is_file() and re.match(r"(?i)licen|copying|notice|unlicense", f.name)]
    lines.append(f"{p['name']} {p['version']}: {p['license']}" + ("" if files else " (no licence file in the crate; Apache-2.0 text below)"))
    for f in files:
        texts.setdefault(f.read_text(encoding="utf8", errors="replace").strip(), []).append(f"{p['name']} {p['version']}")
lines.append("Rust standard library: MIT OR Apache-2.0, see rust-standard-library.html\n")
for t, names in texts.items():
    lines.append("=" * 100 + "\n" + ", ".join(names) + "\n" + "=" * 100 + "\n" + t + "\n")
(out / "rust-crates.txt").write_text("\n".join(lines), encoding="utf8", newline="\n")
(out / "rust-standard-library.html").write_bytes(next(pathlib.Path(sys.argv[3]).glob("share/doc/rust/COPYRIGHT-library.html")).read_bytes())
