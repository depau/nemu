# The operating system

After this chapter you know what runs when inside the firmware, how its parts hand work to each other, and which calls a patch can use. Addresses are for the 3310 firmware 5.79 unless the text says otherwise. Other versions move them.

## Tasks and the scheduler

The firmware is a small real-time operating system. It runs 24 tasks on one processor [M, table below]. A task is a piece of the program with its own stack, and it runs as if it had the processor for itself. The scheduler at 0x298B66 decides which task really has it.

Each task has a fixed priority, a number from 0 to 255. **The lower number wins** [M, 0x298C12]. The system is preemptive: when an interrupt or a message makes a more important task ready, the running task loses the processor at once, without being asked. In 6.4 seconds with four key presses there were 796 switches because a task waited and 713 because a more important one was ready [M, hooks in a run].

The switch itself is at 0x2E520C. It saves the registers on the old stack, exchanges the stack pointers and takes the registers from the new stack [M: read in 5.79].

| What | Where in 5.79 [M: read there, and seen in runs] |
|---|---|
| Table that creates the tasks | flash 0x31C30C, 24 rows of 12 bytes |
| Lowest address of each stack | flash 0x32E318, 24 pointers |
| Task control blocks | RAM 0x106130, 24 rows of 16 bytes |
| Number of the running task | RAM 0x104845 |
| List of ready tasks, by priority | RAM 0x104868 |

A row of the creation table and a task control block look like this [M, 0x299510 and 0x299570]:

```text
creation row    +0 entry point  +4 stack size  +6 priority
                +7 size of the normal queue  +8 size of the urgent queue
                +9 if not 0, a first message (0xB1) waits at the start
control block   +0, +4 links  +8 saved stack pointer  +12 priority
                +13 state  +14 task number  +15 flags
```

State 1 is running, 2 is ready, 3 waits for a semaphore or for room in a queue, and 4 waits for a message [M: read in the calls below].

Stacks are filled with 0xAA at the start. Each switch checks that the lowest word of the running stack is still 0xAAAAAAAA. If not, it calls the fatal error routine 0x2EEBAE with code 6 [M, 0x2E5210].

## The 24 tasks

Nobody has published names for the 3310's tasks. We drove the phone in the emulator with calls, text messages, a charger, tunes, a game, the cable, an alarm, a SIM PIN and the security menu, and logged who ran, who sent what to whom and which hardware each task touched [M: runs of 5.79, 2027-01-01]. The roles are our reading of that log [I: from the log]. Chapter 5 has the conversations.

| Task | Entry 5.79 | Entry 6.39 | Stack | Priority | Role |
|---|---|---|---|---|---|
| 0 | 0x2E0E04 | 0x2E1C54 | 668 | 255 | the idle loop |
| 1 | 0x290730 | 0x291448 | 560 | 100 | keypad, and much of the drawing |
| 2 | 0x2444D8 | 0x244710 | 1132 | 15 | runs rarely, role unknown |
| 3 | 0x2E9F6C | 0x2EB000 | 552 | 11 | sends to the DSP |
| 4 | 0x2EDB04 | 0x2EE9A4 | 848 | 10 | receives from the DSP |
| 5 | 0x2E8900 | 0x2E977C | 5000 | 120 | the user interface |
| 6 | 0x2C9F6C | 0x2CA514 | 500 | 56 | sound: drives the buzzer |
| 7 | 0x2DA734 | 0x2DB584 | 376 | 12 | answers requests from the cable |
| 8 | 0x2AC6E0 | 0x2AD460 | 412 | 14 | the cable, FBUS |
| 9 | 0x2B8F64 | 0x2B9D38 | 456 | 20 | writes to the DSP when there is sound, probably its tones |
| 10 | 0x22E650 | 0x22E7FC | 900 | 22 | radio layer 1 |
| 11 | 0x260A4C | 0x26120C | 464 | 30 | radio layer 2 |
| 12 | 0x20F1C8 | 0x20F1C8 | 608 | 42 | mobility management, MM |
| 13 | 0x251228 | 0x254800 | 532 | 40 | radio resources, RR |
| 14 | 0x267700 | 0x265498 | 852 | 44 | call control, CC |
| 15 | 0x23D638 | 0x23D818 | 464 | 53 | choice of the network and registration |
| 16 | 0x2B0410 | 0x2B119C | 440 | 50 | text messages |
| 17 | 0x22A578 | 0x22A724 | 524 | 75 | battery and charger |
| 18 | 0x21D610 | 0x21D5E0 | 776 | 67 | the SIM for all others |
| 19 | 0x29D0F4 | 0x29B5D0 | 568 | 68 | the SIM reader |
| 20 | 0x2F0C1C | 0x2F1B94 | 560 | 60 | ran only in the first second |
| 21 | 0x2EAE44 | 0x2EBAC0 | 600 | 131 | ran only in the first second |
| 22 | 0x2ECC1E | 0x2EDA9A | 1200 | 21 | ran only while the phone looked for a network |
| 23 | 0x2CA8EE | 0x2CB7A6 | 464 | 105 | ran only in the first second |

Firmware 6.39 has the table at 0x31E774, 6.07 at 0x31D41C and 5.13 at 0x311A44. Stacks and priorities are the same in all of them, but **5.13 has another order**: its task 12 is task 14 of the table, and its 13 and 14 are 12 and 13 [M: read in 5.13]. Look at the table of your version before you use a task number.

For the Nokia 3210 with firmware 6.00, bitplane's [task registry](https://github.com/bitplane/nokia-dct3-re/blob/master/docs/rtos_tasks.md) describes 23 tasks from a table with rows of the same size. Its names are the project's own, and it warns that they do not hold for another firmware.

## Messages, timers and semaphores

A message is one 32 bit word: a small number, or the address of a block of memory [M for the word, I for the two uses]. Each task has a normal and an urgent queue. A waiting task looks at expired timers first, then at the urgent queue, then at the normal one [M, 0x2992D4].

| 5.79 | 6.39 | Arguments | What it does [M: read in 5.79 and 6.39] |
|---|---|---|---|
| 0x2992D4 | 0x299FEC | none | waits for the next message and returns it |
| 0x299134 | 0x299E4C | task, message | sends, and waits while the queue is full |
| 0x29921C | 0x299F34 | task, message | sends without waiting, returns 0 if the queue is full |
| 0x2996B8 | 0x29A3D0 | task, message | as the first send, urgent queue |
| 0x2997B0 | 0x29A4C8 | task, message | as the second send, urgent queue |
| 0x298D78 | 0x299A90 | number | takes a semaphore, waits while it is taken |
| 0x298DF6 | 0x299B0E | number | gives the semaphore back |
| 0x299AF8 | 0x29A810 | size | gets a block of memory, waits until there is one |
| 0x299A36 | 0x29A74E | address | frees the block |
| 0x2E4116 | 0x2E4F66 | none | locks all interrupts, can be nested |
| 0x2E4130 | 0x2E4F80 | none | unlocks them |

The 5.79 column was read and run. The 6.39 column was found by comparing the code. Whoever receives a block of memory as a message frees it.

A semaphore guards something that only one task may use at a time. There are 23, at RAM 0x1048B4, and all start free [M, 0x299654].

Timers are messages with a delay. The flash table at 0x31C42C, right after the tasks, has 273 rows of 8 bytes, and the second byte is the task that gets the message [M, 0x2995E4]. When the time is over, the interrupt puts the timer in that task's list [M, 0x298ACC].

## The 3410 has 30 tasks

The 3410 has the same kernel, compiled anew. Its table is at 0x4A2F44 in 5.06c and at 0x4A39C4 in 5.46, with the same kind of rows [M: read in both]. Stacks and priorities match the 3310's tasks, moved by one from 7 on:

| 3310 | 3410 |
|---|---|
| 0 to 6 | the same |
| 7 to 20 | 8 to 21 |
| 21 | 25 [I, by its priority 131] |
| 22, 23 | the same |
| none | 7, 24, 26, 27, 28, 29 |

Task 7 is the Java machine: it has a stack of 20000 bytes, and it wakes when a MIDlet opens [M: run of 5.06c]. Tasks 27, 28 and 29 carry data calls: 27 runs PPP, 28 controls the call and 29 handles the radio link [I: from the log of a data call in Nemu, see [chapter 5](05-messages.md#who-talks-to-whom)]. Tasks 24 and 26 are open.

In 5.06c the two normal sends are 0x2F84E4 and 0x2F85A8, the urgent ones 0x2F89FA and 0x2F8AC0, and receive is 0x2F8658 [M: read in 5.06c].

## The idle loop

Task 0 has the worst priority, so it runs only when all others wait. It goes round about every 3 milliseconds [M: runs of 5.79, 2027-01-01]. Each round does housekeeping at 0x2C1996 and looks at ten records at 0x10D518. Those records are no tasks: they name blocks of the flash's storage area, and the routine behind them erases a block [M: read in 5.79].

Then the loop asks seven routines whether the phone may sleep. If one says no, it sets the byte 0x11186C and waits until the next interrupt clears it. If all agree, it goes to the path at 0x2E0EB6 that unmasks the "end of sleep" interrupt and calls 0x2E4278 [M, disassembly], which probably stops the clock [I: from its place after that interrupt]. Nemu's runs never got that far [M: runs of 5.79, 2027-01-01].

The housekeeping also checks the firmware's own sum, once per start: all 16 bit words from 0x200024 up to the PPM area, against the value at 0x200022 [M, 0x2D2240]. If it is wrong, the phone restarts about 3 seconds after the start, and then says "Contact service". [Chapter 12](12-first-change.md#the-sums-and-what-checks-them) has the runs.

## Interrupts

MAD2 has two kinds of interrupts. The fast kind, FIQ, has the DSP and the most urgent hardware, the normal kind, IRQ, the rest. From Blacksphere's [interrupts page](https://web.archive.org/web/20160119id_/http://nokix.sourceforge.net/help/blacksphere/sub_100hardware/sub_331x/sub_interrupts.htm), which MAME and MADos confirm [H: the three agree]:

| Line | Source |
|---|---|
| FIQ 0 | a packet arrived from the DSP |
| FIQ 2, 3 | the serial chip of MBUS |
| FIQ 4 | the timer with a target reached its target |
| FIQ 5 | the slow timer wrapped |
| FIQ 6 | the SIM card reader has a byte |
| FIQ 8 | a periodic tick, see below |
| IRQ 0 | a key state changed |
| IRQ 2 | the power chip, CCONT: a second passed, the charger changed, the alarm |
| IRQ 3 | the end of a sleep |
| IRQ 4 | the DSP finished a piece of work |
| IRQ 6 | the end of a flash erase or write |

MAD2 register 0x0C is the main switch for both. The firmware writes 10 to lock them and 5 to allow them [M, 0x2E4116 and the emulator's `mad2.rs`]. FIQ enters at 0x2E50A0 and IRQ at 0x2E4F38. On the way out both can call the scheduler, and this is where a task is interrupted for a more important one [M: read in 5.79]. The software interrupt is not used as a system call: its handler at 0x2F0BA4 stores the state and stops [M: read in 5.79].

## Time and sleep

| Timer | Rate |
|---|---|
| Fast timer, FIQ 4 at its target | 33055 Hz, from 13 MHz / 384 with 125 of 128 steps [M, djr, and MAME within 0.02 %] |
| Slow timer, FIQ 5 when it wraps at 0x7FFF | 1057 Hz from a 32768 Hz crystal [M, MAME, MADos] |
| Periodic FIQ 8 | 100 Hz [M, bitplane]. MAME has 1 kHz. The conflict is in [chapter 11](11-open-questions.md) |

The firmware counts hundredths of a second with FIQ 8, which supports 100 Hz [M, bitplane].

In sleep the main clock stops and only the slow timer runs. It or an interrupt wakes the phone [M, bitplane]. An emulator can use this to save host time.

The clock with the time of day is in CCONT, registers 0x07 to 0x0A, seconds to days, binary [M, Blacksphere and MAME]. It runs from the phone's battery and has none of its own, so it stops when the battery is taken out [M, Blacksphere]. At each start the firmware compares CCONT registers 0x0B, 0x0C, 0x0D and the upper half of 0x0F with bytes in its settings, at 0x49C to 0x4A1. If one differs, the chip was without power and the clock must be set again. The date is at 0x498 [H: runs of 5.79 and 6.39].

Two periods matter to emulator authors. About every 31 seconds the phone adds up what current each activity took and corrects its picture of the battery [H: runs of 5.79 and 6.39]. And CCONT switches the phone off 32 seconds after the last write to its watchdog register [H: Nokia's service manual and MADos], see chapter 3.

## What a modder takes from this

- Code in a task should wait with 0x2992D4, never in a loop. A busy loop does not stop more important tasks, but it starves all less important ones [I, from the priorities].
- Show something by sending a message to the task that owns the display, not by writing to the display from elsewhere [I: two tasks that write at once would mix their bytes].
- In an interrupt, use only the calls that do not wait: 0x29921C, 0x2997B0 and 0x298DF6. They notice the interrupt and leave the switch for later [M, they test 0x111608].
- To find the system in another version, search for 24 rows with the stack sizes and priorities above [M, this found it in every 3310 image that we tried].
- After a change to the program, correct its sum in both places, see chapter 12. That chapter also has a small patch that sends a message.
- The patcher [NokiX](https://sourceforge.net/projects/nokix/) finds its places by byte patterns instead of addresses, so one patch fits many versions. See chapter 8.

## Sources and thanks

- **bitplane (Gareth Davidson)**, [nokia-dct3-re](https://github.com/bitplane/nokia-dct3-re) (licence "Other", documents read only, visited 2026-12): the task registry of the 3210, sleep, FIQ 8 at 100 Hz.
- **wumpus**, author unknown, *Project Blacksphere* pages [interrupts](https://web.archive.org/web/20160119id_/http://nokix.sourceforge.net/help/blacksphere/sub_100hardware/sub_331x/sub_interrupts.htm) and [timers](https://web.archive.org/web/20160119id_/http://nokix.sourceforge.net/help/blacksphere/sub_100hardware/sub_331x/sub_timers.htm) (no licence stated, archived, visited 2026-12).
- **Sandro Ronco / MAME team**, [nokia_3310.cpp](https://github.com/mamedev/mame/blob/master/src/mame/nokia/nokia_3310.cpp) (BSD-3-Clause, visited 2026-12): the timer rates.
- **g3gg0 and contributors**, [MADos](https://github.com/g3gg0/mados) (LGPL-2.1, visited 2026-12): the slow timer's wrap and the watchdog.
- **djr-747**, *nokia-dct3-emulator documentation* (GPL-2.0, read only, visited 2026-12): the fast timer's 125-of-128 rule.
- **Arkadiusz Wahlig [Yak]**, [NokiX](https://sourceforge.net/projects/nokix/) and [his page about it](https://arkadiusz.wahlig.eu/NokiX.html) (visited 2026-12).
- The task system of 5.79 was measured in this project on 2027-01-01, by reading the firmware and by running it in the emulator with hooks on the calls, the stacks and the hardware registers. For the 31 seconds and the clock see the [implementation note](../../research/2026-12-27-3310-implementation-research.md).
