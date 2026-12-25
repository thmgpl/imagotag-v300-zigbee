#!/usr/bin/env python3
"""Builds the bootloader and the tag firmware from source (needs Rust).

  release/imagotag-zigbee.hex           everything, for flashing over the wires
  release/imagotag-zigbee-X.Y.Z.zigbee  update for Zigbee2MQTT

Raise `version` in firmware/Cargo.toml before a new release: the tag only takes a newer one.
"""
import argparse
import os
import subprocess
from pathlib import Path

from elftools.elf.elffile import ELFFile
from intelhex import IntelHex

import tag

ROOT = Path(__file__).resolve().parent.parent
TARGET = "thumbv8m.main-none-eabihf"


def build(folder, name):
    subprocess.run(["cargo", "build", "--release"], cwd=ROOT / folder, check=True)
    base = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / folder / "target"))
    image = IntelHex()
    with open(base / TARGET / "release" / name, "rb") as file:
        for segment in ELFFile(file).iter_segments("PT_LOAD"):
            if segment["p_filesz"]:
                image.puts(segment["p_paddr"], segment.data())
    return image


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--package-only", action="store_true", help="leave the .hex file alone")
    args = parser.parse_args()
    boot, program = build("bootloader", "imagotag-bootloader"), build("firmware", "imagotag-zigbee")
    if boot.minaddr() != 0 or boot.maxaddr() >= tag.PROGRAM_START or program.minaddr() != tag.PROGRAM_START:
        raise SystemExit("The programs are at the wrong addresses")
    program.padding = 0xFF
    raw = program.tobinstr()
    version = tag.program_version(raw)
    out = ROOT / "release"
    package = out / f"imagotag-zigbee-{tag.version_text(version)}.zigbee"
    package.write_bytes(tag.package(raw, version))
    print(package.name, package.stat().st_size, "B")
    if not args.package_only:
        boot.merge(program)
        boot.write_hex_file(str(out / "imagotag-zigbee.hex"))
        print(f"imagotag-zigbee.hex: bootloader and version {tag.version_text(version)}, program {len(raw)} B")


if __name__ == "__main__":
    main()
