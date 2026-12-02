import gzip
import os
import struct
import sys

def pack(out_path: str, entries: list[tuple[str, str]]) -> None:
    raw = bytearray()
    for rel_name, src_path in entries:
        with open(src_path, "rb") as f:
            data = f.read()
        nb = rel_name.encode("utf-8")
        raw.extend(struct.pack("<I", len(nb)))
        raw.extend(nb)
        raw.extend(struct.pack("<Q", len(data)))
        raw.extend(data)
    compressed = gzip.compress(bytes(raw), compresslevel=6)
    os.makedirs(os.path.dirname(os.path.abspath(out_path)), exist_ok=True)
    with open(out_path, "wb") as f:
        f.write(compressed)
    print(f"Packed {len(entries)} files ({len(raw)} B -> {len(compressed)} B) into {out_path}")

if __name__ == "__main__":
    if len(sys.argv) < 3:
        print("usage: pack_payload.py <out.fbpkg> <rel=src> ...")
        sys.exit(1)
    out = sys.argv[1]
    items = []
    for arg in sys.argv[2:]:
        rel, src = arg.split("=", 1)
        items.append((rel, src))
    pack(out, items)
