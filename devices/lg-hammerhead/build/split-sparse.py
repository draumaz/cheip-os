"""Split a raw Cheip OS image for HHZ11d, which rejects sparse FILL chunks."""
import argparse
import struct
from pathlib import Path

BLOCK = 4096
STRIDE = 114688  # 448 MiB per download, plus sparse headers
HEADER = struct.Struct("<I4H4I")
CHUNK = struct.Struct("<2H2I")
RAW, SKIP = 0xCAC1, 0xCAC3


def split(image, output):
    size = image.stat().st_size
    blocks, tail = divmod(size, BLOCK)
    if tail or not 0 < blocks <= 0xFFFFFFFF:
        raise ValueError("expected a nonempty raw image aligned to 4096 bytes")
    with image.open("rb") as src:
        if src.read(4) == struct.pack("<I", 0xED26FF3A):
            raise ValueError("input is already sparse")
        src.seek(0)
        output.mkdir()  # Refuse to mix files from different builds.
        for index, start in enumerate(range(0, blocks, STRIDE)):
            count = min(STRIDE, blocks - start)
            after = blocks - start - count
            path = output / f"part{index}.simg"
            with path.open("xb") as dst:
                # Each part addresses the entire image. Only its RAW range
                # should change when written after the previous part.
                dst.write(HEADER.pack(0xED26FF3A, 1, 0, HEADER.size, CHUNK.size,
                                      BLOCK, blocks, 1 + bool(start) + bool(after), 0))
                if start:
                    dst.write(CHUNK.pack(SKIP, 0, start, CHUNK.size))
                left = count * BLOCK
                dst.write(CHUNK.pack(RAW, 0, count, CHUNK.size + left))
                while left:
                    data = src.read(min(left, 1024 * 1024))
                    if not data:
                        raise EOFError("image truncated while splitting")
                    dst.write(data)
                    left -= len(data)
                if after:
                    dst.write(CHUNK.pack(SKIP, 0, after, CHUNK.size))
            print(path)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("image", type=Path)
    parser.add_argument("output", type=Path, help="new output directory")
    args = parser.parse_args()
    split(args.image, args.output)
