# Kernel

After this chapter you know how the BB5 firmware runs many things on one core: its tasks and message queues, how a sleeping task is woken, its timers, the watchdog, and the restart reasons it writes before a fresh start.

The firmware's kernel is small and non-standard. It is not Linux, and its names below are Nemu's working vocabulary, not names the firmware uses for itself [I].

## Tasks

The kernel runs up to 68 tasks: the 5300's table holds 68 live blocks, and the 2700's twin 69 [H: RM-146 bring-up notes round 6, the task tables of both phones, traced live]. Each task has a control block:

| Offset | Meaning |
|---|---|
| +0xC | priority |
| +0xD | state: 1 = ready, 2 = running, 4 = parked |
| +0xE | id |
| +0xF | flags |
| +0x14, +0x18 | ready-list links |
| +0x1C | stack pointer |

[H: RM-146 bring-up notes round 6; the 5300's blocks form a table at 0xD837CCBC + 0x20 * index.] The parked state is the kernel's "waiting for something": a parked task does not run until the event it named arrives.

Scheduling is fixed priority [I]: with several tasks ready, the highest priority runs. The OS measures time in units of 5 ms [M: `crates/nemu-family-rap/src/board.rs`, the timer-44 factor], and sleeps and timeouts are whole units.

## Message queues

Every task has a queue. The kernel's post routine at 0xF04FE9F4 sends a message into a ring: each task owns a slot at 0xD837F814 + 0x1C * id, with a pointer ring at +0xC, a count at +0x10 and a capacity of 0x0C messages [H: RM-146 bring-up notes round 6].

The receive routine at 0xF04FF570 pops from a linked list at +8 first, and from the ring only when the list is empty [H: RM-146 bring-up notes round 6]. The distinction matters when a task parks, as the next section shows.

### The wake rule: how a parked task comes back

A parked task can wake in two ways [H: RM-146 round 6, live traces]:

1. **List delivery.** Anything posted through the linked list wakes the task at once, even if the ring still holds messages.
2. **Interrupt lines.** Each line handler feeds a small task that posts to the waiting task through the list.

The subtle part is a one-bit "skip pending" flag in the task's flags byte, bit 0 of +0xF. It means "messages already queued have been seen": while it is armed, a waking task skips the ring drain and parks again. The flag is armed on the way to sleep, and only a linked-list delivery clears it (the clear sites are 0xF04FF6C2 and 0xF04FF75C) and lets the ring be drained again [H: RM-146 round 6].

![Two ways to wake a waiting task. A message by the linked list clears the skip flag, the task runs and also empties its ring. A message by the ring wakes the task only if the skip flag is not set. If it is set, the task parks again and the message stays in the ring.](img/wake.svg)

## The nap: giving buffers back and waiting for room

The flag matters most in the 5300's audio path. To follow the story one needs a short picture of the link to the DSP, which [chapter 05](05-messages.md) has in full.

The CPU and the DSP send each other messages through two **rings**, one for each direction. A ring has 16 places, called **cells**, and each holds one short message. A message of more than 14 bytes does not fit. Its sender puts it into a buffer in shared memory, and the cell only says where it is. Whoever received it gives the buffer back later, with a cell of its own kind, 2, 0x19, that can name up to three buffers. Two interrupt lines tell the CPU about the rings: line 19 means "the DSP sent something", line 21 means "the DSP has taken cells, there is room again" [M: `crates/nemu-family-rap/src/dsp.rs`, header comment].

On the CPU one task serves this link. We call it **the pump**. On the 5300 it is task 0x30. This is what it does, in the order in which it happens [H: RM-146 rounds 9 and 9b, live traces on the 5300. That the long messages come from the DSP follows from the place of their buffers, `crates/nemu-family-rap/src/dsp.rs`]:

![The nap of the 5300 in six steps between the pump and the DSP. 1: three long messages come in buffers, and the pump counts them. 2: it posts the sleep sentinel to itself. 3: it gives the three buffers back with one cell and rings the doorbell. 4: it sets its skip flag and parks. 5: the DSP takes the cell and raises line 21, room again, and a handler posts to the pump by the list. 6: the flag is cleared and the pump runs again. If line 21 never comes, the pump stays parked and the phone restarts about 28 seconds after the start.](img/nap.svg)

1. The DSP sends three long messages, each in a buffer. The pump passes each one on, and counts them: 0, 1, 2.
2. After the third, the pump posts a note to itself. It is not a message with a buffer but a fixed mark, `BEEFCAFE 10AD1337`. We call it the sleep sentinel.
3. The pump gives the three buffers back with one cell and rings the DSP's doorbell.
4. It sets its skip flag and parks.
5. The DSP takes the cell out of the ring and raises line 21: room again.
6. The handler of line 21 makes a small task post to the pump through the linked list. That clears the skip flag, and the pump runs again.

So the phone gives three buffers back, and waits until the DSP has noticed.

The counter is at [0xD83853C8+8]. It counts the long messages, not everything in a session. It goes back to 0 at one place only, where the sentinel is posted, and a wake with another kind of message does not reset it [H: RM-146 round 9]. Byte 8 of the give-back cell says which of its words count [H: RM-146 round 9b, and `crates/nemu-family-rap/src/dsp.rs`, cell kinds].

An emulator that empties the CPU's ring without raising line 21 leaves out step 5. Then the pump stays parked with its flag set, a later message that should stop the sound lies in the ring unread, and the phone restarts about 28 s after its start, at 6490 M instructions. That was the 5300's longest bring-up bug [H: RM-146 round 9b]. The 2700 keeps line 21 masked at boot and has no sentinel in its image at all, so it cannot get into this wait [H: RM-146 rounds 9 and 9b].

**When a real DSP raises line 21 is open.** Nemu first raised it each time it had emptied the ring. That ends this wait, but then the phone fails a check at its start and shows "Contact service" [H: four runs in Nemu, 2027-01-01, in [Bringing up another phone](../bringing-up-a-phone.md#9-the-right-finding-in-the-wrong-dose)].

## Timers

The kernel keeps its own timer wheel on top of two hardware timers [M: `crates/nemu-family-rap/src/board.rs`; the wheel itself is inferred]. It calibrates against the free-running 32768 Hz counter at PA 0x20040490 and stores the factor at 0xD8000FBC [M: boot log, timer calibration; `crates/nemu-family-rap/src/board.rs`]. Timer 44 runs at 8192 Hz and carries the OS's 5 ms units. Timer 36 is a second counter, which the keypad scan waits on [M: `crates/nemu-family-rap/src/board.rs`; boot log, timer 36]. An earlier note put the free-running counter at 131072 Hz, four times too fast. The measurement wins [M: superseded, then boot log].

The kernel also takes deadlines in the AVILMA real-time clock for things that must survive a restart, like the alarm [M: `docs/research/2026-12-27-rm561-clock-advance.md`]: the alarm is a minute resolution wake in AVILMA register 5, handled by AVILMA's own interrupt, not the kernel's wheel [M: `crates/nemu-family-rap/src/cbus.rs`].

## Watchdog

The watchdog is in AVILMA, register 0x17, bits 0 to 5 [M: `crates/nemu-family-rap/src/cbus.rs`, 0xF03D298C]. Writing 0x20 kicks it, and writing 0 switches the phone off [M: `crates/nemu-family-rap/src/cbus.rs`, 0xF029A27E]. The kernel kicks it from its tick [I]. If the kernel dies, the phone switches off rather than hanging: that is a deliberate design choice, and an emulator that never raises the watchdog's timeout never sees a phone switch itself off [I].

The nap of the 5300 in the section above has nothing to do with this watchdog: it is a wait inside the program.

## How code reaches the kernel

A task reaches its kernel with an ordinary subroutine call: the traces show the audio pump calling the post routine 0xF04FE9F4 and the receive routine 0xF04FF570 with plain branch-and-link instructions [H: RM-146 bring-up notes, rounds 6 and 9]. No trap sits between a task and the kernel. The word "service" in these notes always means a service of the secure ROM, reached by the gateway below.

The CPU exceptions have their own table. The firmware maps RAM at virtual 0xFFFF0000 and writes its vector table there before it unmasks interrupts [M: `crates/nemu-family-rap/src/lib.rs`, 0xF01009C8]. 0xF0482986 sets the IRQ slot to 0xF0DA01A0, and that entry returns at once while the interrupt controller is masked, so it reads a line number only when interrupts are on [M: `crates/nemu-family-rap/src/intc.rs` and `lib.rs`]. The undefined-instruction slot's handler is 0xF0100C58 [M: `crates/nemu-family-rap/src/lib.rs`]. An earlier note mixed the two addresses up, and the corrections table in chapter 10 lists it. What the undefined-instruction handler does is not decoded, and no trace has shown the firmware making kernel service calls through it [I].

The secure-ROM gateway of chapter 03 is a different mechanism again, reached by a call into the ROM's address space, and used for the signed services (protected applications, serial numbers, the DRM key) [M: `crates/nemu-family-rap/src/secure_rom.rs`].

## Restart reasons

When the phone resets itself, it gives a number as the reason. Here all of them are hexadecimal, with the decimal number in brackets, because tools show one or the other. A write to PA 0x20032D14 does the reset: the value 4 for reason 0x0C, else 2 [M: `crates/nemu-family-rap/src/lib.rs`, 0xF029A268]. The reasons known so far:

| Reason | What it means | Where it comes from |
|---|---|---|
| 0x03 (3) | the security self-test failed, and the screen says "Contact service" | 2700, in a run where the table of protected applications was damaged [M: boot log, the security self-test]. The 5300 has shown the same screen after its test `ST_SIM_LOCK_TEST` had failed, see [Bringing up another phone](../bringing-up-a-phone.md#9-the-right-finding-in-the-wrong-dose) |
| 0x09 (9) | the DSP was there, but later did not answer the question whether it is alive | read from the program, never seen [M: `crates/nemu-family-rap/src/dsp.rs`, 0xF04537E4] |
| 0x0C (12) | not known. It is the only reason that is written with the value 4 | read from the program, never seen [M: `crates/nemu-family-rap/src/lib.rs`]. See [Open questions](11-open-questions.md#restart-reason-0x0c) |
| 0x0D (13) | an assert: the program checked something that must be true, and it was not. A Bluetooth chip that is silent for 2.5 s ends this way | both phones [M: boot log, pc 0xF029A26A] |
| 0x16 (22) | the memory manager found a free block of size 0. An interrupt had come between two unmaskings, which was a fault of the emulator | 2700 [H: `crates/nemu-family-rap/src/intc.rs`, boot log] |
| 0x18 (24) | the DSP never spoke in the 5 s that it has, or the ROM's check of its program failed | both phones [M: boot log, 0xF0453D00, 0xF0D882F8] |
| 0x1D8 (472) | a wait in the transport task of the file service, OBEX, ended with an error that it has no answer to | 5300 [H: RM-146 notes, "Restarts"] |

So 0x18 and 0x09 are both about a silent DSP, but at different times: 0x18 when it never began, 0x09 when it stopped.

Reason 0x1D8 is worth a line of its own. On the 5300 it was also the end of the nap story above: with the pump parked for good, the wait ran out. With line 21 raised this restart is gone [H: RM-146 rounds 9b and 9c], but another fault comes instead, see [the nap](#the-nap-giving-buffers-back-and-waiting-for-room). The 2700 never showed it.

One pitfall for readers of these records: a restart reason is sometimes a return address that happens to sit in the reason slot, not a reason at all. The 5300 once reported "0xF0A56DED", which is the return address of the message-0x1259 restart path, not a number the firmware chose [H: RM-146 notes, "Restarts"]. Treat any reason that looks like a code address as a stack artefact first.

For a modder, the reason is the first thing to read from a phone that restarts in a loop: it says which subsystem lost patience [I].

## Sources and thanks

- Nemu's own bring-up records: the [RM-146 bring-up notes](../../../docs/re/rm146-notes.md) (rounds 6, 9 and 9b, the task tables, the wake rule, the nap and line-21 traces, the transport restarts, on both phones), [docs/bringup/rm561-boot-log.md](../../../docs/bringup/rm561-boot-log.md) (timers, calibration, restart reasons), [docs/research/2026-12-27-rm561-clock-advance.md](../../../docs/research/2026-12-27-rm561-clock-advance.md) (time server, alarms), and [docs/research/2026-12-26-c3emu-core-porting-inventory.md](../../../docs/research/2026-12-26-c3emu-core-porting-inventory.md) (early task and queue facts from **lori47**'s public emulator notes, c3emu, GPL-3.0. The nap protocol, the skip flag and the counter rate were later corrected by Nemu's own traces).
- The Linux Retu and Tahvo drivers, original code by Juha Yrjölä, David Weinehall, Mikko Ylinen and others, copyright Nokia Corporation, rewritten by Aaro Koskinen, now at https://git.kernel.org/pub/scm/linux/kernel/git/torvalds/linux.git/plain/drivers/mfd/retu-mfd.c and .../drivers/input/misc/retu-pwrbutton.c, GPL-2.0, visited 2027-01-01: the watchdog bits of the AVILMA class, as a cross-check. Facts only, no code or text.
