# Glossary

After this page you know the short names that the chapters use. Where a short name has a long form that we could find in a source, it is given. For some there is none, and then the table says only what the thing is.

## Words of both generations

| Word | What it is |
|---|---|
| ASIC, baseband chip | the one large chip with the processor, the DSP or the link to it, and most of the circuits around them. MAD2 in the 3310, a RAP chip in the 2700c |
| CPU | the ARM processor that runs the phone's main program |
| DSP | a second processor for radio and sound, with a program of its own |
| Access burst | the short first call of a phone to the network: "give me a channel" |
| Content, image | the files that are in the phone when it is new: games, tones, pictures |
| Doorbell | a register. One processor writes to it to tell the other that there is something to read |
| M (as in 4800 M) | million instructions of the CPU since the start, the clock of all our runs. In the 2700c, 235 M are about one second |
| PPM | the language pack: the texts of one region's languages, and on the 3310 the fonts and tones too. We found no official long form |
| Journal | a list to which one only adds. The newest entry for a place counts. The settings of the 3310 are kept like this |
| Queue, mailbox | where messages for a task wait |
| Semaphore | a lock in the kernel: only one task at a time can hold it |
| Signalling channel, traffic channel | the small radio channel on which phone and network arrange things, and the larger one that carries a call |
| Skip flag | one bit of a task: messages that wait already do not wake it. See [chapter 04](bb5/04-kernel.md) of BB5 |
| Task | a part of the program with its own stack. The kernel decides which one runs |
| Watchdog | a timer in the power chip. If the program does not write to it in time, the phone switches off |

## BB5: the 2700 classic and the 5300

| Word | What it is |
|---|---|
| AVILMA, BETTY | the two power chips. AVILMA has the clock, the watchdog and the power key, BETTY the lights and the USB detection |
| CBUS | the serial line to these two chips |
| Cell | one of the 16 places in a ring, 16 bytes long |
| IRAM | 16 KB of fast memory inside the RAP chip. The rings are in it |
| ISI | the messages between the phone's servers and their clients. The sources do not agree on a long form |
| MCUSW | Nokia's name for the phone's main program in the flash: the kernel and all applications |
| MDI | the link between CPU and DSP: two rings, a doorbell and three interrupt lines. The firmware's own texts call it so |
| Medium | the first byte of a message: which link it travels on |
| MTC | the server that switches the phone between its modes, such as normal, flight mode and off |
| NOLO | the boot loader in the flash, in two stages. It starts MCUSW |
| Object | a number in a message that tells several conversations with one server apart |
| PA before a number | physical address: what the chip puts on its bus |
| PA_ in a name | protected application: a signed helper program that only the ROM starts |
| PASUBTOC | the table in the flash that lists the protected applications |
| Phonet | Nokia's way to carry ISI messages over a link, such as USB |
| Pump | our word for the task that serves the link to the DSP |
| RAP | the family of baseband chips in these phones |
| Resource | the number of a server inside the phone, such as 0x02 for text messages |
| Retu, Tahvo | the two power chips of earlier phones of this family, such as the 5300: what AVILMA and BETTY are in the 2700c |
| Ring | a row of cells that is used in a circle. One side writes, the other reads |
| RM-561, RM-146 | Nokia's type codes of the 2700 classic and the 5300 |
| Service group | a number of servers that are started together |
| Tag | one entry of the list that the loader gives to the kernel: the size of the RAM, or a part of the flash |
| TOC | the table of contents of the flash, at 0x40000 in the 2700c and at 0x20000 in the 5300 |
| Trace port | addresses to which the firmware writes its own log, such as "Divide by zero". A phone in use shows it nowhere |
| VA | virtual address: the number that the program uses. The memory unit turns it into a PA |

## DCT3: the 3310 and the 3410

| Word | What it is |
|---|---|
| CCONT | the power chip: regulators, clock, watchdog, the measuring of voltages, and the SIM card's line |
| CHAPS | the chip that controls charging |
| COBBA | the chip between the DSP and the analogue world: microphone, earpiece and part of the radio |
| EEPROM area | the last part of the flash, which holds the settings. Older phones had a chip of its own for it |
| FAID | 12 bytes made from the flash check and the phone's identity. They are written into the phone and are in no firmware file |
| FBUS, MBUS | the two serial lines at the service contacts |
| FIASCO | the form in which Nokia's installers hold the parts of a DCT3 firmware |
| HAGAR | the radio chip |
| MAD2 | the baseband chip, with the processor and the DSP |
| MCU | the part of the flash with the main program. Also the processor itself |
| NHM-5, NHM-2 | Nokia's type codes of the 3310 and the 3410 |

## Java, themes and the cable

| Word | What it is |
|---|---|
| CLDC, MIDP | the two standards that say what Java can do on a phone |
| JAD | a small text file that describes a program and says where its JAR is |
| JAR | the program itself, a ZIP file |
| MIDlet | a Java program for a phone |
| NTH | a theme, a ZIP file with pictures and a description |
| OBEX | the protocol for sending and listing files over USB, Bluetooth and infrared |
| WBXML | XML in a short binary form, used for settings messages |

## Sources

The meanings are those of the chapters, where each fact has its mark and its source. That the long form of ISI is open is said in [Sources and thanks](sources.md). The name MDI is from a text in the firmware, "MCU MDI ERROR!" [M: boot log].
