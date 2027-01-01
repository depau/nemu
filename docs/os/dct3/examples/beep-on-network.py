#!/usr/bin/env python3
"""Let a 3310 with firmware 5.79 beep when it reports the network to the user interface.

An example of a hook that sends a message to a task, explained in chapter 12.
All tasks tell the user interface, task 5, about events through one routine.
This tool puts a small function into empty flash and lets that routine call it
in place of "send". The new function sends the event on as before. If it is the
network event, it also sends a message to task 6, which plays a tone.

Usage: beep-on-network.py <flash.fls> <output.fls>

Only for 5.79: every address below is another one in other versions. The tool
stops if it does not find what it expects.
"""

import struct
import sys

BASE = 0x200000  # CPU address of the first byte of the flash
PPM = 0x340000  # the program's sum ends here
SUMS = (0x200022, 0x3CFFFA)  # the phone wants the same sum in both places

SEND = 0x299134  # send(task, message), waits while the queue is full
SEND_NOW = 0x29921C  # the same without waiting, returns 0 if the queue is full
ALLOCATE = 0x299AF8  # allocate(size), waits until there is memory
CALL_SITE = 0x2E880C  # where the event routine calls SEND_NOW
FREE = 0x32ED20  # empty flash, all 0xFF, up to the PPM

NETWORK_EVENT = 0x5399
SOUND_TASK = 6
TONE = 0x0D  # the one that tells that a charger is connected
TONE_TABLE = 0x320414  # 8 bytes for each tone
START = 2


def call(at, target):
    """The two halfwords of a Thumb BL from `at` to `target`."""
    offset = target - (at + 4)
    return struct.pack(">HH", 0xF000 | offset >> 12 & 0x7FF, 0xF800 | offset >> 1 & 0x7FF)


def function(at):
    """Our own code. It is called with r0 = 5, the task, and r1 = the message."""
    half = lambda *codes: struct.pack(f">{len(codes)}H", *codes)
    code = half(0xB530)  # push {r4, r5, lr}
    code += half(0x880C)  # ldrh r4, [r1]         the event: once sent, the message is not ours
    code += call(at + len(code), SEND_NOW)
    code += half(0x1C05)  # adds r5, r0, #0       did it work? The caller wants to know
    code += half(0x4808)  # ldr  r0, network_event
    code += half(0x4284)  # cmp  r4, r0
    code += half(0xD10A)  # bne  done
    code += half(0x2008)  # movs r0, #8
    code += call(at + len(code), ALLOCATE)
    code += half(0x4906)  # ldr  r1, tone
    code += half(0x6001)  # str  r1, [r0]
    code += half(0x4906)  # ldr  r1, command
    code += half(0x6041)  # str  r1, [r0, #4]
    code += half(0x1C01)  # adds r1, r0, #0
    code += half(0x2000 | SOUND_TASK)  # movs r0, #6
    code += call(at + len(code), SEND)
    code += half(0x1C28)  # done: adds r0, r5, #0
    code += half(0xBD30)  # pop  {r4, r5, pc}
    code += half(0x46C0)  # nop, the words must be at a multiple of 4
    assert len(code) == 0x2C
    return code + struct.pack(">IIBBH", NETWORK_EVENT, TONE_TABLE + 8 * TONE, TONE, START, 0)


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    with open(sys.argv[1], "rb") as file:
        data = bytearray(file.read())

    def put(at, new, old):
        place = slice(at - BASE, at - BASE + len(new))
        if data[place] != old:
            sys.exit(f"beep-on-network: {at:#x} is not as in firmware 5.79")
        data[place] = new

    code = function(FREE)
    put(FREE, code, b"\xff" * len(code))
    put(CALL_SITE, call(CALL_SITE, FREE), call(CALL_SITE, SEND_NOW))
    total = sum(struct.unpack(f">{(PPM - BASE - 0x24) // 2}H", data[0x24:PPM - BASE])) & 0xFFFF
    for at in SUMS:
        struct.pack_into(">H", data, at - BASE, total)

    with open(sys.argv[2], "wb") as file:
        file.write(data)
    print(f"{len(code)} bytes at {FREE:#x}, called from {CALL_SITE:#x}, sum now {total:#06x}")


if __name__ == "__main__":
    main()
