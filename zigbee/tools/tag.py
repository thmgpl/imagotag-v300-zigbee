#!/usr/bin/env python3
"""Flashing tool for the SES-imagotag V300 (EFR32FG22), used with a Raspberry Pi Pico running debugprobe.

  tag check     read the debug lock, changes nothing
  tag unlock    erase the factory firmware and remove the lock (can't be undone)
  tag flash     write the Zigbee firmware
  tag status    show what the running firmware is doing
  tag pack      turn a program into a .zigbee file for updates over Zigbee2MQTT

The lock is handled through the DCI of Silicon Labs Series 2 chips (AN1303): access port 1,
registers 0x1000 (write), 0x1004 (read) and 0x1008 (status) behind TAR/DRW.
"""
import argparse
import logging
import struct
import sys
import time
import zlib
from pathlib import Path

HERE = Path(__file__).resolve().parent
FIRMWARE = HERE.parent / "release" / "imagotag-zigbee.hex"
TARGET = "efr32fg22c121f256gm40"

AP1 = 0x0100_0000
TAR, DRW, IDR = 0x04, 0x0C, 0xFC
DCI_IDR = 0x5477_0002
DCI_WRITE, DCI_READ, DCI_STATUS = 0x1000, 0x1004, 0x1008
WRITE_PENDING, READ_VALID = 1 << 0, 1 << 8
READ_SE_STATUS = 0xFE01_0000
ERASE_DEVICE = 0x430F_0000


class Problem(Exception):
    pass


class Dci:
    """Commands for the Secure Engine. They work on a locked chip too."""

    def __init__(self, dp):
        self.dp = dp
        found = dp.read_ap(AP1 | IDR)
        if found != DCI_IDR:
            raise Problem(
                f"The DCI port returned 0x{found:08X} instead of 0x{DCI_IDR:08X}. This isn't an EFR32 Series 2 "
                "or the connection is bad. Check the marking on the chip (FG22 C121...) and the wires."
            )

    def _read(self, register):
        self.dp.write_ap(AP1 | TAR, register)
        return self.dp.read_ap(AP1 | DRW)

    def _wait(self, ready, deadline):
        while not ready(self._read(DCI_STATUS)):
            if time.monotonic() > deadline:
                raise Problem("The chip doesn't answer the DCI command. Disconnect power for 5 s and try again.")
            time.sleep(0.001)

    def _next(self, deadline):
        self._wait(lambda status: status & READ_VALID, deadline)
        return self._read(DCI_READ)

    def command(self, code, timeout=1.0):
        deadline = time.monotonic() + timeout
        for word in (8, code):  # message length in bytes, command
            self._wait(lambda status: not status & WRITE_PENDING, deadline)
            self.dp.write_ap(AP1 | TAR, DCI_WRITE)
            self.dp.write_ap(AP1 | DRW, word)
        header = self._next(deadline)
        if header >> 16:
            raise Problem(f"The chip rejected command 0x{code:08X}, code {header >> 16}.")
        return [self._next(deadline) for _ in range((header & 0xFFFF) // 4 - 1)]

    def lock(self):
        """(locked, erase allowed)"""
        words = self.command(READ_SE_STATUS)
        if len(words) > 5:
            words = words[4:]
        if len(words) < 4:
            raise Problem(f"Unknown answer to the status command: {[hex(word) for word in words]}")
        return bool(words[3] & 1), bool(words[3] & 2)


def find_pack():
    packs = sorted(HERE.glob("*.pack"))
    if not packs:
        raise Problem(
            "The .pack file with the chip description is missing. Download "
            "SiliconLabs.GeckoPlatform_EFR32FG22_DFP (see docs/flashing.md) and put it in the tools folder."
        )
    return packs[-1]


class Connection:
    """A pyOCD session that retries when the chip doesn't answer (asleep, or a weak contact).

    With reset=True it pulses the RESET pin before the next try: right after a start the tag is awake.
    """

    ATTEMPTS = 8
    RETRY = "Target not detected", "No cores were discovered"

    def __init__(self, open_session, reset):
        self.open_session, self.reset, self.link = open_session, reset, None

    def __enter__(self):
        from pyocd.core.exceptions import Error

        for left in reversed(range(self.ATTEMPTS)):
            link = self.open_session()
            try:
                self.link = link.__enter__()
                return self.link
            except Error as error:
                if not left or not any(text in str(error) for text in self.RETRY):
                    raise
            if left == self.ATTEMPTS - 1:
                print("The tag doesn't answer, still trying...")
            if self.reset:
                self._pulse(link.probe)

    def __exit__(self, *error):
        return self.link.__exit__(*error)

    @staticmethod
    def _pulse(probe):
        from pyocd.probe.debug_probe import DebugProbe

        probe.open()
        try:
            probe.connect(DebugProbe.Protocol.SWD)
            probe.assert_reset(True)
            time.sleep(0.05)
            probe.assert_reset(False)
            probe.disconnect()
        finally:
            probe.close()


def session(args, *, cores, reset=False, **options):
    from pyocd.core.helpers import ConnectHelper
    from pyocd.core.session import Session

    probes = ConnectHelper.get_all_connected_probes(blocking=False, print_wait_message=False)
    if not probes:
        raise Problem("No probe found. Is debugprobe_on_pico.uf2 on the Pico, and is it plugged into USB?")
    if len(probes) > 1 and not args.probe:
        names = ", ".join(probe.unique_id for probe in probes)
        raise Problem(f"Several probes found, pick one with --probe: {names}")
    probe = next((probe for probe in probes if args.probe in (None, probe.unique_id)), None)
    if probe is None:
        raise Problem(f"No probe called {args.probe}")
    settings = {
        "frequency": args.freq,
        "adi.v5.max_invalid_ap_count": 0,
        "allow_no_cores": not cores,
        "warning.cortex_m_default": False,
        **options,
    }
    return Connection(lambda: Session(probe, options=settings), reset)


def quiet():
    """A locked chip shows no core, so pyOCD logs errors that mean nothing here."""
    logging.getLogger("pyocd").setLevel(logging.CRITICAL)


def check(args):
    quiet()
    with session(args, cores=False, reset=True, target_override="cortex_m", connect_mode="attach") as link:
        locked, erasable = Dci(link.board.target.dp).lock()
    print("The connection works, this is an EFR32 Series 2.")
    if not locked:
        print("Debug lock: OFF. You can flash it: tag flash")
    elif erasable:
        print("Debug lock: ON. The factory firmware can't be read,")
        print("only erased: tag unlock")
    else:
        print("Debug lock: ON and erasing is disabled. This chip can't be reprogrammed.")


def unlock(args):
    quiet()
    with session(args, cores=False, reset=True, target_override="cortex_m", connect_mode="attach") as link:
        dci = Dci(link.board.target.dp)
        locked, erasable = dci.lock()
        if not locked:
            print("The tag isn't locked, nothing to do.")
            return
        if not erasable:
            raise Problem("Erasing is disabled on this chip, it can't be unlocked.")
        print("The factory firmware will be erased for good. There is no way to back it up.")
        if input("Type ERASE to continue: ").strip() != "ERASE":
            print("Stopped, nothing was changed.")
            return
        dci.command(ERASE_DEVICE, timeout=10.0)
        link.board.target.dp.assert_reset(True)
        time.sleep(0.1)
        link.board.target.dp.assert_reset(False)
    print("Erased. Disconnect the tag's power for 5 s, connect it again and run: tag check")


def flash(args):
    from intelhex import IntelHex
    from pyocd.core.target import Target
    from pyocd.flash.file_programmer import FileProgrammer

    path = Path(args.file)
    if not path.is_file():
        raise Problem(f"No such file: {path}")
    image = IntelHex(str(path))
    # After a real reset this chip doesn't stop for the debugger, it just boots from flash.
    # So the core is halted while running and pyOCD sets its registers itself ("emulated" reset).
    options = {"target_override": TARGET, "pack": str(find_pack()), "connect_mode": "halt", "reset_type": "emulated"}
    with session(args, cores=True, reset=True, **options) as link:
        core = link.board.target.selected_core
        core.halt()
        # The stack limit set by the running firmware would stop the flash algorithm.
        core.write_core_registers_raw(["msplim_s"], [0])
        # Only the pages used by the program: the network keys at the end of flash stay.
        FileProgrammer(link, chip_erase="sector").program(str(path))
        target = link.board.target
        for start, end in image.segments():
            if bytes(target.read_memory_block8(start, end - start)) != image.tobinstr(start, end - 1):
                raise Problem(f"Verification failed at 0x{start:X}-0x{end:X}. Flash it again.")
        # Pin reset: only after it (and after inserting batteries) the tag draws the start screen.
        target.reset(Target.ResetType.NSRST)
    print("Written and verified. The start screen should show up in about a minute.")


# Memory and package layout: tag-core/src/update.rs, identity: firmware/src/update.rs
PROGRAM_START, PROGRAM_SIZE = 0x2000, 0x3A000
MAX_PACKAGE = 0x30000 - 4096
BOARD = 0x035B
OTA_MANUFACTURER, OTA_IMAGE_TYPE = 0x6D69, 0x035B
IDENTITY = b"IMTAG-ID"


def program_version(raw):
    """Version number stored in the program, or None."""
    at = raw.find(IDENTITY)
    return int.from_bytes(raw[at + 8:at + 12], "little") if at >= 0 else None


def package(raw, version):
    """Zigbee update file: OTA header with the compressed program inside."""
    if not 8 <= len(raw) <= PROGRAM_SIZE:
        raise Problem(f"The program is {len(raw)} B and there is room for {PROGRAM_SIZE} B.")
    stack, reset = struct.unpack_from("<II", raw)
    if not (0x2000_1000 <= stack <= 0x2000_8000 and reset & 1 and PROGRAM_START <= reset < PROGRAM_START + PROGRAM_SIZE):
        raise Problem("This isn't a program for this tag: it has to start at 0x2000.")
    # Window of 2^13, that's all the RAM the bootloader has for it.
    packer = zlib.compressobj(9, zlib.DEFLATED, -13, 9)
    packed = packer.compress(raw) + packer.flush()
    if zlib.decompress(packed, -13) != raw:
        raise Problem("Compression failed.")
    header = b"IMTAGFW\x01" + struct.pack(
        "<7I", BOARD, len(raw), zlib.crc32(raw), len(packed), zlib.crc32(packed), version, 0)
    payload = header + struct.pack("<I", zlib.crc32(header)) + packed
    if len(payload) > MAX_PACKAGE:
        raise Problem(f"The compressed program is {len(payload)} B and there is room for {MAX_PACKAGE} B.")
    return struct.pack(
        "<IHHHHHIH32sI", 0x0BEEF11E, 0x0100, 56, 0, OTA_MANUFACTURER, OTA_IMAGE_TYPE, version, 2,
        b"imagotag RFRTx035B", 56 + 6 + len(payload)) + struct.pack("<HI", 0, len(payload)) + payload


def pack(args):
    from intelhex import IntelHex

    path = Path(args.file)
    if not path.is_file():
        raise Problem(f"No such file: {path}")
    if path.suffix.lower() == ".hex":
        image = IntelHex(str(path))
        image.padding = 0xFF
        if image.maxaddr() < PROGRAM_START:
            raise Problem("There is no program at 0x2000 in this file.")
        raw = image.tobinstr(PROGRAM_START, image.maxaddr())
    else:
        raw = path.read_bytes()
    version = program_version(raw)
    if args.version:
        parts = [int(part) for part in args.version.split(".")]
        if len(parts) != 3 or not all(0 <= part < 256 for part in parts):
            raise Problem("The version has to be three numbers, like 0.3.0")
        version = parts[0] << 16 | parts[1] << 8 | parts[2]
    if version is None:
        raise Problem("This program has no version inside. Give one: --version 0.3.0 (higher than the current one).")
    text = version_text(version)
    target = Path(args.output) if args.output else path.with_name(f"imagotag-zigbee-{text}.zigbee")
    data = package(raw, version)
    target.write_bytes(data)
    print(f"Done: {target} ({len(data)} B, version {text})")


def version_text(version):
    return f"{version >> 16}.{version >> 8 & 0xFF}.{version & 0xFF}"


STAGES = {
    1: "reset", 2: "38.4 MHz clock", 3: "sleep timer clock", 4: "external flash", 5: "panel", 6: "radio",
    7: "crypto", 8: "MAC layer", 9: "IEEE address", 10: "network keys", 11: "application",
    12: "looking for a network", 13: "running",
}
SCREEN = {
    0: "OK", 1: "drawing", 2: "battery too low", 3: "panel timed out", 6: "bad image",
    7: "unknown panel",
}
PROBE = {0: "not checked", 1: "recognised", 2: "unknown OTP content", 3: "unknown ID"}
EVENTS = {
    1: "joined", 2: "Zigbee start failed", 3: "no network found", 4: "rejoined",
    5: "rejoin failed", 6: "trying to rejoin", 7: "router lost", 8: "saving keys failed", 9: "profile error",
}
UPDATES = {0: "none yet", 1: "waiting to be installed", 2: "installed, waiting for the network", 3: "OK", 4: "failed, running the previous version"}
# Word order: firmware/src/diag.rs
MAGIC = b"IMGODIAG"
WORDS = 40
# The unused part of the stack starts right after the diagnostic block. It's filled with this at boot.
STACK_PAINT = b"\xCC" * 4


def describe(words):
    text = lambda at, count: b"".join(word.to_bytes(4, "little") for word in words[at:at + count]).rstrip(b"\0").decode("ascii", "replace")
    signed = words[17] - (1 << 32) if words[17] >> 31 else words[17]
    network = words[18]
    rows = [
        ("Firmware version", version_text(words[34])),
        ("Stage", STAGES.get(words[4], words[4])),
        ("Stopped at stage", STAGES.get(words[33], words[33]) if words[33] else "no"),
        ("Uptime", f"{words[24]} s, boot no. {words[3]}, reset cause 0x{words[5]:X}"),
        ("Battery", f"{words[16]} mV"),
        ("Temperature", f"{signed / 100:.1f} C"),
        ("External flash", f"{words[7]:06X}" + ("" if words[7] == 0xEF4013 else " (expected EF4013)")),
        ("Panel", f"{PROBE.get(words[8], words[8])}, ID {words[9]:06X}, type {text(10, 4) or '-'}"),
        ("Screen", f"{SCREEN.get(words[20], words[20])}, drawn {words[21]}, last one {words[22] / 1000:.1f} s"),
        ("BUSY line", "works" if words[23] else "no data" if not words[21] else "NOT working"),
        ("IEEE address", f"0x{words[15]:08x}{words[14]:08x}"),
        ("Network", f"channel {network >> 8 & 0xFF}, address 0x{network >> 16:04X}" if network & 1 else "not joined"),
        ("Network event", f"{EVENTS.get(words[19] >> 8, '-')}, status {words[19] & 0xFF}"),
        ("Update", UPDATES.get(words[35], words[35])),
        ("NFC taps", words[26]),
        ("Crystal tuning", words[6]),
    ]
    if words[27]:
        rows.append(("PROGRAM ERROR", f"{words[27]} times, last one {text(29, 4)}:{words[28]}"))
    return rows


def status(args):
    options = {"target_override": "cortex_m", "connect_mode": "attach"}
    with session(args, cores=True, **options) as link:
        ram = bytes(link.board.target.read_memory_block8(0x2000_0000, 32 * 1024))
    at = ram.find(MAGIC)
    while at >= 0 and at % 4:
        at = ram.find(MAGIC, at + 1)
    if at < 0:
        raise Problem("This firmware isn't in memory. Did you flash it (tag flash)?")
    words = [int.from_bytes(ram[at + 4 * i:at + 4 * i + 4], "little") for i in range(WORDS)]
    free = at + 4 * WORDS
    while ram[free:free + 4] == STACK_PAINT:
        free += 4
    rows = [*describe(words), ("Lowest free stack", f"{free - at - 4 * WORDS} B")]
    for name, value in rows:
        print(f"{name:24} {value}")


def main():
    parser = argparse.ArgumentParser(prog="tag", description="Flash a SES-imagotag V300 tag with a Pico")
    parser.add_argument("--freq", type=int, default=None, help="SWD clock in Hz, lower it if you get errors")
    parser.add_argument("--probe", help="probe ID when there are several")
    commands = parser.add_subparsers(dest="command", required=True)
    for name, function, freq, text in (
        ("check", check, 100_000, "read the debug lock, changes nothing"),
        ("unlock", unlock, 100_000, "ERASES the factory firmware and removes the lock"),
        ("flash", flash, 1_000_000, "write the Zigbee firmware"),
        ("status", status, 1_000_000, "what the running firmware is doing"),
        ("pack", pack, 0, "make a .zigbee file for Zigbee2MQTT"),
    ):
        command = commands.add_parser(name, help=text)
        command.set_defaults(function=function, default_freq=freq)
        if name in ("flash", "pack"):
            command.add_argument("file", nargs="?", default=str(FIRMWARE))
        if name == "pack":
            command.add_argument("--version", help="like 0.3.0, default: the one stored in the program")
            command.add_argument("--output", help="output file name")
    args = parser.parse_args()
    args.freq = args.freq or args.default_freq
    try:
        args.function(args)
    except Problem as problem:
        sys.exit(f"ERROR: {problem}")
    except ImportError as error:
        sys.exit(f"ERROR: missing library ({error}). Install it: py -m pip install pyocd")
    except Exception as error:  # pyOCD errors have many types
        sys.exit(
            f"ERROR: {type(error).__name__}: {error}\n"
            "Usually: no power on the tag, SWCLK/SWDIO swapped, a bad contact on a pad, or the debug lock is on.\n"
            "You can also slow the clock down: tag --freq 50000 check"
        )


if __name__ == "__main__":
    main()
