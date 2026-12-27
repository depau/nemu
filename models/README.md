# Phone profiles

One KDL file for each model of phone. Nemu builds the phone from it. What belongs in one, how to write one and how to add a phone: [phones-as-data.md](../docs/phones-as-data.md). The files here are part of the program.

- [rm561.kdl](rm561.kdl): Nokia 2700 classic
- [nhm5.kdl](nhm5.kdl): Nokia 3310
- `*-installers.txt`: what is in the files that they link to

## Format

```kdl
model "RM-561" format=1 family="rap" name="Nokia 2700 classic" {
    firmware-links {
        link "https://example.org/rm561" "Example, 1 GB, free account"
    }
    component "firmware" {
        fake-sim #true
    }
    component "lcd" width=240 height=320 evidence="H" {
        panel-id 0x01 0x80 0x52 evidence="I"
    }
}
```

- `model`: the maker's code, with letters, digits, `.`, `_` and `-`. `format` is always 1. `family` says which chipset it is, `name` is for the user.
- `firmware-links`: up to 16 pages where a user can get firmware for this model; can be left out. Each `link` has the address and what is there, up to 100 letters. Only `https://`, up to 500 letters. Nemu shows the text with the name of the host, and only opens the page in the browser: it never downloads firmware.
  - `file` instead of `link` leads to single files: `file "https://example.org/{file}" "free account" "0581007 9.97"`. The name of the file goes to the place of `{file}`. Behind the text come the firmwares to suggest, by product code and version. They must be in one of the lists `*-installers.txt` in this folder, and the program must know the list.
- `component`: a part of the phone. If there are several of a kind, each needs an `id`.
- A fact is a name with one or more values: whole numbers up to 0xFFFFFFFF, texts in quotes, `#true` or `#false`. A fact with one value can also stand behind the component, as `width=240`.
- `//` starts a comment, `\` at the end of a line continues it. Other things that KDL has, such as `/-` or types in brackets, are not used here.
- A file can have 256 KB, with 64 components.

Every fact and component must be known to Nemu.

## Evidence

| Tag | Meaning |
|---|---|
| `evidence="H"` | Confirmed by two or more sources |
| `evidence="M"` | Single source |
| `evidence="I"` | Inferred, or a placeholder that nothing confirms |

A tag on a component covers its facts, unless one has its own. Nemu checks only the spelling. Without a tag nothing is claimed. Say in a comment where a fact comes from, and record it there when sources disagree.

## The family `rap`

Pins 0 to 0x1F are GPIO bank 0, 0x20 to 0x3F bank 1, 0x40 to 0x4F bank 2. "Must" components are in every phone; the others mean that the phone has that part.

| Component | Facts |
|---|---|
| `firmware`, must | What every version for this model has in common. `program-va`: the address that the program is linked to. `started-after-ms`: the first screen is there by then. `fake-sim`: the firmware has a SIM card of its own. `synthetic-drm-key`: a setting; `#true` lets Nemu answer the request for a DRM key with a made-up one, see decision 5 in [architecture.md](../docs/architecture.md#decisions). The last two are `#false` if missing. `hardware-version`: 4 characters that the factory writes into the flash; without it, a phone that has none may restart itself when a computer starts to synchronise |
| `cpu`, must | `clock-hz` |
| `nor-flash`, must | `size` (32 to 128 MB), `erase-block-size`, `command-set` (`"intel"`), `manufacturer-id`, `device-id` |
| `sdram`, must | `base`, `size` (4 to 128 MB) |
| `lcd`, must | `width`, `height` (16 to 1024), `controller` (`"mipi-dcs"`), `panel-id` (3 bytes), `byte-time-ns`. `tearing-pin`, on bank 0: the display says there when it begins to show its memory anew; can be left out |
| `keypad`, must | `row-pins`: driven by the scan. `column-pins`: read by it. `keys`: the names, for the first column all rows, then for the second and so on; `""` where there is no key |
| `avilma`, must | `chip-id`, `irq-pin`, `power-key`: the key that hangs on this chip |
| `betty`, must | `chip-id`, `irq-pin` |
| `battery`, must | `voltage-adc`, `type-adc`, `temperature-adc`: what the ADC measures, 0 to 1023. `lower-voltage-adc`: the same for less than a full battery, from one bar up; `voltage-adc` is the full one. Without it the battery is always full |
| `i2c-chip` | `address`, `reset-values`: pairs of a register and its value; the other registers are 0. Each needs an `id` |
| `bcm2048` | `manufacturer-id`, `version-id`, `reset-pin`, `host-wake-pin`, `cts-pin`: Bluetooth |
| `card-slot` | `detect-pin`: high = card in |
| `camera` | `address` on I2C, `width` and `height` as it is mounted, lying (640x480 to 4000x4000, multiples of 4). The sensor is Nemu's own and shows what the camera of the device sees |
| `usb`, `vibra` | none |

Names of keys: `0` to `9`, `star`, `hash`, `up`, `down`, `left`, `right`, `centre`, `soft_left`, `soft_right`, `call`, `end`, `menu`, `clear`.
