// What follows from a file without standing in it: facts of a whole family, and chips that an ID identifies. One table for
// all phones, never an entry for a single one. Every entry has its source; what is disputed or only likely is left out.
// The research documents are in docs/research/.

const kilo = ohm => `${(ohm / 1000).toFixed(ohm < 10000 ? 1 : 0)}\u00A0kΩ`
const volts = millivolts => `${(millivolts / 1000).toFixed(2)}\u00A0V`

export const families = {
  dct3: {
    name: 'DCT3',
    memory: {
      // Address windows, not the sizes of the chips. BS-MEM, MAME and djr agree:
      // docs/research/2026-12-26-3310-hardware.md §2.3; lib.rs::Hardware::memory.
      source: ['docs/research/2026-12-26-3310-hardware.md#23-memory-map', 'DCT3 memory-map sources'],
      fixed: [
        [0x00000000, 0x10000, 'Boot ROM / low SRAM alias', 'H', 'Boot ROM window at reset; after boot, an alias of the start of SRAM.'],
        [0x00010000, 0x1000, 'DSP shared RAM', 'H', 'Memory shared by the ARM CPU and the DSP.'],
        [0x00011000, 0x1000, 'DSP upload alias', 'M', 'Alias used for bulk uploads; research §2.2.'],
        [0x00020000, 0x100, 'MAD2 I/O registers', 'H', 'Peripheral registers, not general-purpose RAM.'],
        [0x00030000, 2, 'DSP interface', 'H', 'DSP interrupt and interface control.'],
        [0x00040000, 4, 'MCU interface', 'H', 'Chip selects, wait states, bus width and byte order.'],
      ],
      sram: { base: 0x00100000, evidence: 'H' },
      flash: { base: 0x00200000, window: 0x400000, evidence: 'H' },
    },
    // 2026-12-26-3310-hardware.md, 2.1 and 2.2: schematic, service manual of the 3210, System Module manual of the NPB-1. Which
    // MAD2 it is differs (MAD2WD1, MAD2PR1), so it is not named. ARMv4T: ARM's manual of the ARM7TDMI, DDI 0210.
    // Clock: `mad2::CLOCK` in crates/nemu-family-dct3.
    always: {
      soc: [['ASIC', 'TI MAD2, with CPU and DSP'], ['DSP', 'TMS320C54x, program in mask ROM']],
      cpu: [['Core', 'ARM7TDMI'], ['Architecture', 'ARMv4T, big-endian'], ['Clock', '13\u00A0MHz']],
    },
    // The same, 2.10: [SYS], [BS-CCONT].
    parts: {
      ccont: [['Functions', 'Regulators, charging, real-time clock, watchdog, SIM interface'], ['ADC', '10 bits, 8 channels']],
      // crates/nemu-family-dct3/src/flash.rs: the firmware of this family drives it with Intel's commands.
      'nor-flash': [['Command set', 'intel']],
    },
    battery: {
      channels: { 'voltage-adc': 'battery-voltage-channel', 'type-adc': 'battery-type-channel', 'temperature-adc': 'battery-temperature-channel' },
      // MADos, and `set_battery_voltage` in ccont.rs.
      voltage: adc => volts((adc + 22) * 6.25),
      // To 2.8 V, and a reference of 1.5 V. 150 kOhm: 2026-12-27-3310-implementation-research.md, from bitplane's 5510; for
      // the phones with a BLB-2 it is 100 kOhm: 2027-01-01-8210.md.
      type: adc => {
        const input = adc / 1023 * 1.5, ohm = pull => pull * input / (2.8 - input)
        // 2026-12-26-3310-hardware.md, 2.12: [LPC-BLC2], [SYS] p17; 2027-01-01-8210.md.
        const pack = [[150000, 75000, 'BLC-2'], [150000, 5600, 'BMC-3'], [100000, 68000, 'BLB-2']]
          .find(([pull, wanted]) => Math.abs(ohm(pull) / wanted - 1) < .05)
        return kilo(ohm(pack ? pack[0] : 150000)) + (pack ? ` (${pack[2]})` : '')
      },
      // The thermistor has 47 kOhm at 25 degrees, against 100 kOhm (same places). Its curve is not known, so other
      // resistances stay what they are.
      temperature: adc => {
        const ohm = 100000 * adc / (1023 - adc)
        return Math.abs(ohm / 47000 - 1) < .02 ? `25\u00A0°C (NTC ${kilo(ohm)})` : `NTC ${kilo(ohm)}`
      },
    },
  },
  rap: {
    name: 'BB5, RAP',
    memory: {
      source: ['crates/nemu-family-rap/src/lib.rs#L180-L232', 'Firmware MMU table and Nemu address map'],
      // Broad, contiguous windows from the firmware's static MMU table. Names do not imply that
      // every register in the window is understood.
      fixed: [
        [0x08000000, 0x4000, 'Internal RAM', 'I', 'Nemu’s boot tag supplies this base and size, from a reference harness; the hardware extent is not independently verified here.',
          ['docs/research/2026-12-26-c3emu-core-porting-inventory.md#L93-L106', 'Reference-harness IRAM mapping']],
        [0x14000000, 0x1000, 'Peripheral window (function not known)', 'M', 'Mapped by the firmware; the device is not identified.'],
        [0x20010000, 0x1000, 'Peripheral window (function not known)', 'M', 'Mapped by the firmware; the device is not identified.'],
        [0x20020000, 0x3000, 'Camera and display window', 'M', 'Includes unidentified registers around the camera and display controllers.'],
        [0x20030000, 0x7000, 'Peripheral and clock window', 'M', 'Includes CBUS, GPIO, keypad, I²C, clocks, SIM, memory card and USB.'],
        [0x20040000, 0x4000, 'Timers, DSP link and DMA window', 'M', 'Includes semaphores and unidentified registers.'],
        [0x20050000, 0x3000, 'Peripheral window (function not known)', 'M', 'Mapped by the firmware; the device is not identified.'],
        [0x20100000, 0x100000, 'Trace-port window', 'M', 'Firmware trace channels.'],
        [0x40000000, 0x1000, 'Interrupt controller', 'M', 'Physical controller window from the firmware MMU table.'],
      ],
      // The boot loader is not emulated. Do not promote its constructed boot-info layout to a
      // verified physical map of the real phone, even though the firmware runs with it.
      flash: { base: 0, evidence: 'I',
        source: ['crates/nemu-family-rap/src/lib.rs#L20-L39', 'Nemu boot-map assumptions'],
        note: 'Physical NOR at zero is Nemu’s boot-info mapping, based on a reference harness; not verified on the hardware.' },
      virtualFlash: { base: 0xC0000000, evidence: 'I',
        source: ['crates/nemu-family-rap/src/lib.rs#L20-L39', 'Nemu boot-map assumptions'],
        note: 'NOR virtual window in Nemu’s boot map; its real boot-loader translation is not verified.' },
      landmarks: [
        [0xFFFF0000, null, 'Secure-ROM / high-vectors landmark', 'I',
          'Secure-ROM location is a proxy from another BB5 model, not a measured ROM extent. The firmware later maps RAM here for high exception vectors.',
          ['docs/research/2026-12-26-2700-classic.md#23-memory-map--flash-key-new-evidence', 'BB5 proxy and secure-ROM evidence']],
      ],
    },
    // 2026-12-26-2700-classic.md, 2.2. Whether the chip is a RAPGSM or a RAPS is disputed, so it is not named.
    // ARMv5TEJ: ARM's manual of the ARM926EJ-S, DDI 0198. Byte order: as crates/nemu-cpu-arm926 runs the firmware.
    always: { cpu: [['Core', 'ARM926EJ-S'], ['Architecture', 'ARMv5TEJ, little-endian']] },
    // AVILMA and BETTY: service manual of the RM-561, by 2026-12-26-emu-precedents.md; registers in cbus.rs.
    parts: {
      avilma: [['Functions', 'Regulators, audio, ADC, vibration driver']],
      betty: [['Functions', 'Energy management, battery current']],
      // crates/nemu-family-rap/src/camera.rs and 2026-12-27-rm561-camera.md. The raw format is that of Nemu's own sensor.
      camera: [['Interface', 'SMIA'], ['Sensor output', 'Raw Bayer GR/BG, 8 bits per pixel (Nemu’s own sensor)'], ['Image processing', 'In firmware on the CPU, photos as JPEG']],
    },
    // crates/nemu-family-rap/src/lcd.rs: the firmware sets DCS pixel format 6 and sends 3 bytes for each pixel, red first. The
    // panel's 262k colours are also in the catalogue that 2026-12-26-emu-precedents.md cites.
    controllers: { 'mipi-dcs': [['Pixel format', 'RGB 6:6:6, 18 bits in 3 bytes, red first'], ['Colours', '262,144']] },
    // models/README.md, "The family rap".
    gpio: pin => pin < 0x50 ? `bank ${pin >> 5}, bit ${pin & 31}` : null,
    // `adc` and `temperature_adc` in crates/nemu-family-rap/src/cbus.rs, from the firmware's own calibration.
    battery: {
      channels: { 'voltage-adc': 8, 'lower-voltage-adc': 8, 'type-adc': 1, 'temperature-adc': 2 },
      voltage: adc => volts(2581 + 1.9767 * 1.3196 * adc),
      type: adc => {
        const input = adc * 1.3196
        return input < 2500 ? kilo(120000 * input / (2500 - input)) : null
      },
      temperature: adc => adc > 0 && adc < 1023
        ? `${Math.round(1 / (Math.log(2.127 * adc / (1023 - adc)) / 4000 + 1 / 298) - 273)}\u00A0°C` : null,
    },
  },
}

/** Manufacturer IDs of flash chips (JEDEC JEP106). */
export const flashMakers = { 0x20: 'ST', 0x89: 'Intel', 0xB0: 'Sharp', 0xEC: 'Samsung' }

/** Flash chips by manufacturer and device ID. */
export const flashChips = [
  [0x20, 0x90, 'ST M28W160T', '16 Mbit, ×16, top boot'], // datasheets of M28W160T and M28W160BT; read from a real 3310
  [0x20, 0x88CE, 'ST M28W160CT', '16 Mbit, ×16, top boot'], // datasheet
  [0x89, 0x8890, 'Intel 28F160B3T', '16 Mbit, ×16, top boot'], // jedec_probe.c of Linux, flash.h of U-Boot
  [0x89, 0x88C2, 'Intel 28F160C3T', '16 Mbit, ×16, top boot'], // the same
  [0x89, 0x88C4, 'Intel 28F320C3T', '32 Mbit, ×16, top boot'], // flash.h of U-Boot
  [0xB0, 0x48, 'Sharp LRS1341', '16 Mbit, ×16, top boot, with 2 Mbit of SRAM'], // its data sheet; that the 8210 has it: 2027-01-01-8210.md
  [0x89, 0x8982, 'Intel NU48F512', '512 Mbit, ×16'], // flashing log of an RM-561, 2026-12-26-2700-classic.md, 2.3
]

/** Display controllers by the name in the file. That it is this very chip is not known: compatible ones are common. */
export const controllers = {
  // Its datasheet: https://cdn-shop.adafruit.com/datasheets/pcd8544.pdf. One bit in the memory for each pixel, and Vop, seven
  // bits for the whole glass. The 3410's controller takes the same commands (crates/nemu-family-dct3/src/lcd.rs).
  pcd8544: [['Command set', 'Philips PCD8544 or compatible'], ['Pixel format', '1 bit per pixel, monochrome'], ['Grey levels', '2, no greyscale'],
    ['Contrast', 'Global, 128 steps (Vop)']],
  'mipi-dcs': [['Command set', 'MIPI Display Command Set (DCS)']],
}

/** Chips on the I²C bus by the `id` in the file. An address alone says nothing. */
export const i2cChips = {
  lp5521: ['National Semiconductor LP5521', 'LED driver, 3 channels'], // leds-lp5521.c of Linux, datasheet
  tpa6130a2: ['Texas Instruments TPA6130A2', 'Stereo headphone amplifier'], // tpa6130a2.c of Linux
}

/** Bluetooth chips by the manufacturer ID that they give to Nokia's firmware: hci_nokia.c of Linux. */
export const bluetoothChips = { 0x04: ['Broadcom BCM2048', 'Bluetooth and FM receiver'] }
