# Phone profiles

One KDL file for each model of phone. Nemu builds the phone from it. What belongs in one, how to write one and how to add a phone: [phones-as-data.md](../docs/phones-as-data.md). The files here are part of the program.

- [nsm3.kdl](nsm3.kdl): Nokia 8210
- [nhm5.kdl](nhm5.kdl): Nokia 3310
- [nhm6.kdl](nhm6.kdl): Nokia 3330
- [nhm2.kdl](nhm2.kdl): Nokia 3410
- [rm146.kdl](rm146.kdl): Nokia 5300 XpressMusic
- [rm217.kdl](rm217.kdl): Nokia 6300
- [rm303.kdl](rm303.kdl): Nokia 5310 XpressMusic
- [rm495.kdl](rm495.kdl): Nokia 5130 XpressMusic
- [rm561.kdl](rm561.kdl): Nokia 2700 classic
- [downloads.json](downloads.json): where firmware for them can be downloaded, see below
- [stations.json](stations.json): what the radio receives, see below

## Format

```kdl
model "RM-561" format=1 family="rap" name="Nokia 2700 classic" released="2009-07" {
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

- `model`: the maker's code, with letters, digits, `.`, `_` and `-`. `format` is always 1. `family` says which chipset it is, `name` is for the user. `released`: year and month in which it was first sold, not when it was announced; Nemu shows its models in this order. Your own files can leave it out.
- `firmware-links`: up to 16 pages where a user can get firmware for this model. Only for your own files: those that come with Nemu have their links in `downloads.json`. Can be left out. Each `link` has the address and what is there, up to 100 letters. Only `https://`, up to 500 letters. Nemu shows the text with the name of the host, and only opens the page in the browser: it never downloads firmware.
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
| `firmware`, must | What every version for this model has in common. `program-va`: the address that the program is linked to. `started-after-ms`: the first screen is there by then. `fake-sim`: the firmware has a SIM card of its own. `synthetic-drm-key`: a setting; `#true` lets Nemu answer the request for a DRM key with a made-up one, see decision 5 in [architecture.md](../docs/architecture.md#decisions). The last two are `#false` if missing. `hardware-version`: 4 characters that the factory writes into the flash; without it, a phone that has none may restart itself when a computer starts to synchronise. `loader-images`: names of up to 8 more parts of the flash that the firmware looks for in the boot loader's table. `lock-server`: 1 for firmware that asks the secure ROM about its SIM lock at the start; a phone in Nemu never had one |
| `cpu`, must | `clock-hz`. `clock-ratio`: what the registers 0x20032D20 and 0x20032D24 hold when the program starts, for firmware that asks; 0 if missing |
| `nor-flash`, must | `size` (32 to 128 MB), `erase-block-size`, `command-set` (`"intel"` or `"amd"`), `manufacturer-id`, `device-id` |
| `sdram`, must | `base`, `size` (4 to 128 MB) |
| `lcd`, must | `width`, `height` (16 to 1024), `controller` (`"mipi-dcs"`), `panel-id` (3 bytes), `byte-time-ns`. `tearing-pin`, on bank 0: the display says there when it begins to show its memory anew; can be left out |
| `keypad`, must | `row-pins`: driven by the scan. `column-pins`: read by it. `keys`: the names, for the first column all rows, then for the second and so on; `""` where there is no key. `direct-pins` and `direct-keys`, both or none: keys that have a pin of their own |
| `avilma`, must | `chip-id`, `irq-pin`, `power-key`: the key that hangs on this chip |
| `betty`, must | `chip-id`, `irq-pin` |
| `battery`, must | `voltage-adc`, `type-adc`, `temperature-adc`: what the ADC measures, 0 to 1023. `lower-voltage-adc`: the same for less than a full battery, from one bar up; `voltage-adc` is the full one. Without it the battery is always full |
| `i2c-chip` | `address`, `reset-values`: pairs of a register and its value; the other registers are 0. Each needs an `id` |
| `bcm2048` | `manufacturer-id`, `version-id`, `reset-pin`, `host-wake-pin`, `cts-pin`: Bluetooth. `wake-pin`, on bank 0: low lets the chip sleep; can be left out. A maker from 0x20 to 0x2F is CSR, whose chip has its program already |
| `card-slot` | `detect-pin`, on bank 0 or 1: high = card in. `rests-high`, on bank 1 only: `#true` if it is low only while a card goes in or out; `#false` if missing |
| `slider` | `switch-pin`, on bank 1: high = open. A phone that is slid open and closed; it starts closed |
| `headset` | `detect-pin`, on bank 0 or 1: low = a plug is in the socket; can be left out, but then the phone may not notice that the headset is gone |
| `camera` | `address` on I2C, `width` and `height` as it is mounted, lying (640x480 to 4000x4000, multiples of 4). `record-version`: 20 for firmware that does not know version 30 of the tuning record, which Nemu writes otherwise. `processor`: `"d3300"` if that chip is between the sensor and the phone; then `address` is that of the chip. The sensor is Nemu's own and shows what the camera of the device sees |
| `stw5210`, `tlv320dac33` | `address` on I2C, `irq-pin`: the audio converter between the DSP and the headset, on phones where the music for a headset goes through it |
| `tea5760` | `address`: the FM radio on I2C |
| `tea5761` | none: the FM radio on the bus of `avilma` and `betty` |
| `usb`, `vibra` | none |

Names of keys: `0` to `9`, `star`, `hash`, `up`, `down`, `left`, `right`, `centre`, `soft_left`, `soft_right`, `call`, `end`, `menu`, `clear`, `power`, `volume_up`, `volume_down`, `play`, `forward`, `rewind`, `camera`.

## The family `dct3`

The 3310, 3330, 3410 and 8210 share MAD2, CCONT and the DSP transport. Memory sizes, display dimensions,
key matrix and factory journal location come from the profile. The 3410 is experimental:
stock v5.06c reaches Insert SIM without a card, or standby and menus with Nemu's SIM.
Its offline menu navigation is tested. Java apps and its browser work, too.

The `soc` component's optional `dsp-reset-ready` supplies the read-only status mask for
register 2's bit-2 reset request (zero when absent). `dsp-ping-pong`, false when absent,
selects alternating DSP loader buffers instead of the 3310's ready-word handshake. `dsp-rom` is the
version of the DSP's mask ROM, 1 to 255, for a firmware that asks for it before it loads the DSP, as that
of the 8210 does; without it nothing answers.

## Where firmware can be downloaded: `downloads.json`

One file for all models. It is part of the program now, and is to come from the website one day, so that a dead link can be mended without a new version. It holds links and facts, no firmware.

```json
{
  "format": 1,
  "models": {
    "RM-561": {
      "suggested": ["0581007 9.97"],
      "versions": {"9.97": {"date": "2010-06-18", "note": "What is new about it"}},
      "pages": [{"address": "https://example.org/", "label": "Example, 1 GB, free account"}],
      "sources": [{
        "address": "https://example.org/files/{file}", "label": "free account needed",
        "files": [{"name": "a.exe", "size": 129214454, "crc": "4defd40b", "variants": [
          {"product": "0581007", "version": "9.97", "languages": ["en", "fr"], "games": ["Snake III"], "description": "EURO AE GRAY LATIN AUSTRI"}
        ]}]
      }]
    }
  }
}
```

- `suggested`: what "Add firmware" shows first, in this order: product code, a space and version, or only the version if there is no code. Each must be in one of the files.
- `versions`: what is known about a whole version of a model, by its number. `date` is the day the maker finished it, as "2009-06-04"; `note` is one line of what is different about it. Both can be left out, and so can the whole `versions`.
- `pages`: for looking around. `sources`: where single files are. The name of the file goes to the place of `{file}` in the address, encoded; twice if there is a `?` before it. Only `https://`.
- `label`: what the user reads beside the name of the host, up to 100 letters. Say whether an account is needed.
- `account` in a source: `true` if only people with an account there get the files.
- `size` in bytes and `crc` (CRC-32, hexadecimal) are those of the file as it is downloaded. Nemu recognises it by them.
- `variants`: what is in the file. Empty if there is no firmware in it or if it is damaged. For a language pack of the 3310, `product` is its letter. `product`, `languages`, `games` and `description` can be left out.
- `changed` in a file: `{"by": "…", "from": "5.57", "crc": "…"}` if somebody has changed the maker's firmware. `crc` is that of the firmware itself, as Nemu stores it.
- `note` can stand anywhere, for whoever reads the file.

Nemu ignores fields that it does not know, and leaves out an entry that is not right; the others count. `format` changes only if an older Nemu would misunderstand the file. It then does not use it at all.

## What the radio receives: `stations.json`

The FM radio of the 2700c finds these stations, and Nemu plays them from the internet. For others, put a file with the
same name and format into Nemu's folder; it counts instead of this one, from the next start of a phone.

```json
{"format": 1, "stations": [{"mhz": 90.6, "name": "RAI 1", "stream": "https://icestreaming.rai.it/1.mp3"}]}
```

- `mhz`: 87.5 to 108, at least 0.1 apart.
- `name`: what the phone shows with "RDS on", 8 letters without accents.
- `stream`: the address of an MP3 stream, `http://` or `https://`. Only what a station itself offers to everybody. A
  playlist (`.m3u`, `.pls`) does not work, nor does AAC.

An entry that is not right is left out.
