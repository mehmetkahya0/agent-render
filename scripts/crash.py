"""Names the cycles_bridge.dll offsets of the last crash in daemon.log (or the given log)."""
import bisect, pathlib, re, sys
root = pathlib.Path(__file__).resolve().parents[2]
log = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else root / "app/dist/data/daemon.log"
symbols = []
for line in open(root / "build/bin/cycles_bridge.map", errors="ignore"):
    m = re.match(r"\s*[0-9a-f]{4}:[0-9a-f]{8}\s+(\S+)\s+([0-9a-f]{16})\s+(.*)", line)
    if m:
        symbols.append((int(m[2], 16) - 0x180000000, m[1], m[3].split()[-1]))
symbols.sort()
crashes = [l for l in log.read_text(errors="ignore").splitlines() if l.startswith("crash")]
if not crashes:
    sys.exit("no crash in " + str(log))
print(crashes[-1][:14])
for offset in re.findall(r"cycles_bridge\.dll\+([0-9a-f]+)", crashes[-1]):
    s = symbols[bisect.bisect(symbols, (int(offset, 16), "~")) - 1]
    print(f"{offset:>8}  {s[1][:110]}  {s[2]}")
