# Nokia firmware containers and existing parsers: DCT3 (3310 NHM-5) and BB5/S40 (2700 classic RM-561)

**Date:** 2026-12-26
**Scope:** facts for writing loaders for (a) 3310 update packages, `.fls` files and flash dumps, and (b) RM-561 `mcusw` / `ppm` / `image` files and their 64 MB NOR layout. It also covers installers, manifests, checksums, existing parsers with licences, and unknowns.
**Method:** read-only web research. No firmware image was downloaded or parsed. Two small XML manifests were read from a public archive.org zip.

It extends `2026-12-26-dct3-prior-art.md` and `2026-12-26-2700-classic.md` and does not repeat their hardware or boot material.

**Confidence tags**
- **H**: measured on a corpus by an open-source parser, or confirmed by independent sources.
- **M**: one credible source.
- **L**: weak or old hearsay.
- **[INFERENCE]**: derived here, not stated by a source.

**Licence hygiene**
- The `djr-747` repositories are GPL-2.0. Only their documentation was read, never their source.
- DCT3 facts tagged [S20] come from those documents.

---

## 0. Key findings

1. **3310 `.exe` packages are Windows self-extracting installers.** They are not Symbian packages. Three wrapper families occur among the 3310 files: Freeman, Wise and WinZip SFX ([S1], [S2], [S3]) (H).
2. **The files inside are "FIASCO" block streams.** Each block has tag `0x0B`, a 9-byte header and 24-bit big-endian fields ([S4]) (H). This is unrelated to the Maemo "FIASCO" format handled by 0xFFFF ([S36]).
3. **A DCT3 `.fls` is flat flash bytes with no header.** File offset = CPU address − `0x200000` ([S5], [S20]) (H).
4. **RM-561 `mcusw`, `ppm_*` and `image_*` files share one container**, type `0xB2` ("Phoenix BB5", also called FPSX). They are not encrypted ([S6], [S7], [S8]) (H).
5. **The BB5 record data checksum is an XOR of big-endian 16-bit words.** It is not CRC16, as one existing parser's comment claims ([S7]) (H).
6. **The RM-561 content image is probably not a linear FAT volume.** Its first 16 bytes match a sector-store block header plus a sector slot header. The existing RM-561 report reads it as linear FAT16 at `+0x10`. See §6.
7. **A second archive.org item publicly lists a complete RM-561 09.98 file set** ([S9]). The `2700c RM-561.zip` listing in `Nokia_BB5_firmwares` stays behind a login.
8. **`ngfxe` (Rust, MPL-2.0) is the best reference for every format here.** It states its rules against whole corpora.

---

## 1. DCT3 update packages for the 3310

### 1.1 Installer families

| Family | Structure | Notes |
|---|---|---|
| **Freeman** ([S1]) | NE or PE stub, zero padding, 16-byte trailer, `FI` record, install program, then concatenated gzip members to EOF | 36 in the DCT3 corpus: 24 NE, 12 PE |
| **Wise** ([S2]) | PE stub; overlay = header `0x5C`, three NUL-terminated strings, then raw DEFLATE streams | Each stream is followed by a `u32le` CRC-32 of its output. Some have one zero byte before the CRC |
| **WinZip SFX** ([S10]) | A zip in the `_winzip_` section or the overlay | An ordinary zip after location |
| **InstallShield sets** ([S11]) | `data1.hdr` plus `data<n>.cab` volumes | Per-file raw DEFLATE chunks: 10 KiB output in the InstallShield 5 sets of the DCT3 corpus, 32 KiB from major 6 |

All H.

**Freeman details** ([S1]) (H)
- NE trailer: `NB02` followed by twelve `FF`.
- PE trailer: `u32 | u16 0x0020 | u16 | u32 total length | u32 0`.
- Install program length: `FI+0x56` (NE) or `FI+0x5A` (PE). Its bytes start at `FI+0x130` (NE) or `FI+0x134` (PE).
- gzip member 0 is the setup program.
- gzip member 1 is the package header: tag `0x10` (NE) or `0x20` (PE), title, record count, records.
- NE record: `u16 flags, u32, u32 size, u32 compressed`.
- PE record: `u16 flags, u16, u32, u32, u32 size, u32 compressed`.
- Each record is followed by two Pascal strings: source path and file name.
- Members 2 onward are the stored files, in record order.
- Eleven installers have a zero gap after member 1.

**Wise details** ([S2]) (H)
- File names live in the compiled script and ngfxe does not decode them. Its entries are therefore named `stream-NNN`.
- FIASCO streams have to be recognised by content.

### 1.2 The 3310 packages on archive.org

Sizes and MD5s come from item `Nokia_DCT3_firmwares` ([S12]). They match ngfxe's corpus table ([S3]) (H).

| File | Size | MD5 | Family | Contains |
|---|---:|---|---|---|
| `NHM5_503.exe` | 5,053,162 | `fbb13dbc622dc04a84191e8d263ac9ef` | Freeman (PE) | 05.11, 11 packs |
| `NHM5_511.exe` | 5,053,162 | identical to the above | Freeman (PE) | 05.11, 11 packs |
| `nhm-5_5.13.exe` | 4,563,888 | `7ccaaca60c3d9bed1dc74c8c59ea2faa` | WinZip SFX | 05.13, 10 packs |
| `nhm5_579.exe` | 6,879,419 | `92c24d6c489ede5909a5c8c230046720` | Freeman (PE) | 05.79, 19 packs |
| `nhm5_mcu0587-Jun06-131923.exe` | 7,683,951 | `b724e9cfb9d0395b5a7f40591b381ada` | Freeman (NE) | 05.87, 21 packs |
| `nhm5_mcu607.exe`, `nhm5_mcu607_001.exe` | 7,733,341 | `17d62a81adcc0aa8628996ace84fdd30` | Freeman (PE) | 06.07, 21 packs |
| `3310_6.33.EXE` | 7,989,524 | `de2f45b87df42675ac72877606939306` | Wise | 06.33, 22 packs |
| `nhm5_mcu633.exe` | 7,983,168 | `277bfdea01e49c5a6a88d3bdd6cd648f` | Freeman (PE) | 06.33, 22 packs |
| `nhm5_mcu637.exe` | 7,947,228 | `4599cee8919b60e2f5c0c7031be74fa1` | Freeman (NE) | 06.37, 22 packs |
| `nhm5_mcu0639.exe` | 7,947,388 | `015a153bf53d20531f4857d41fec32ed` | Freeman (NE) | 06.39, 22 packs |

- The file named "503" holds version **05.11**, not 05.03 ([S13], [S14]) (H).
- ngfxe's build list also names `mcu557install.exe` (6,570,591 bytes, version 05.57) ([S13]) (H). Its installer family was not checked here.

### 1.3 Files inside a package

| File | Meaning |
|---|---|
| `nhm5ny06.390` | MCU image, FIASCO stream (final `0` = MCU) |
| `nhm5ny06.39a` … | Language pack (PPM), FIASCO stream; the last letter is the pack letter |
| `<designator>.ini` | Market file |
| `*.pp` | Product profile: 8 hex digits (one 32-bit word), optional line end |

Sources: [S14], [S15] (H).

**Market INI** ([S15]) (H)
- Section `[<designator>_RESTOREFILES]` holds `EraseDefinedArea`, `LowEraseLimit`, `HighEraseLimit`, `ImageFile`, `ROM4ImageFile`, `Market<n>` and `MarketDesc<n>`.
- Each market has its own section naming `PpmFile`, `WugFile` (operator logo), `CliFile` and `PpFile`.
- This is the authoritative pairing of MCU file and language pack.
- 3310 packages use erase limits `0x200000`–`0x3CFFFF` ([S16]) (H).

### 1.4 FIASCO block format (`.390`, `.39a`, …)

There is no file header. The file is blocks back to back from offset 0 ([S4]) (H).

| Offset | Size | Field |
|---:|---:|---|
| `+0` | 1 | `0x0B` |
| `+1` | 3 | CPU address, big-endian |
| `+4` | 1 | Data checksum |
| `+5` | 3 | Data length, big-endian |
| `+8` | 1 | Header checksum |
| `+9` | len | Data |

- **Header checksum:** ones' complement of the byte sum of `+1`…`+7`.
- **Data checksum:** two's complement of the byte sum of the data.
- **Assembly:** place data at `address − 0x200000`, fill holes with `0xFF`.
- **Block size:** `0x2000`, except the last block of a stream.
- **End rule:** a good file ends exactly at EOF. A wrong tag or bad header checksum stops the walk. A bad data checksum only marks the block.
- **Corpus:** 1,590 files and 142,117 blocks. All sums pass apart from one damaged download.
- **Cross-check:** the GPL-2 service tool's docs describe the same tag, 9-byte header, 24-bit address and length, and two checksums ([S20]).
- **Known bug elsewhere:** ngfxe notes that djr-747's emulator reads the length as `u16le` at `+5`, which is wrong ([S4]) (M).

**Size check** [INFERENCE]
- 06.39 MCU: extent `0x130C00` + 153 blocks × 9 = `0x131161` bytes.
- Pack I: `0x90000` + 72 × 9 = `0x90288` bytes.
- Both match the file sizes in MAME's ROM list ([S17]).

**Pack selection:** a release holds many packs at the same address. Load one MCU file and exactly one pack ([S20], [S14]) (H).

### 1.5 Per-version 3310 layout

Offsets are flash offsets; add `0x200000` for the CPU address ([S13], [S14]) (H).

| Version | Date | MCU end | PPM range | Blocks MCU / PPM | DSP code (CPU address) |
|---|---|---:|---|---|---|
| 05.11 | 19-12-01 | `0x130000` | `0x130000`–`0x1D0000` | 152 / 80 | `0x2F3A00`, 30,208 B |
| 05.13 | 11-01-02 | `0x130000` | `0x130000`–`0x1D0000` | 152 / 80 | `0x2F3A00`, 30,208 B |
| 05.57 | 05-07-02 | `0x12BA00` | `0x140000`–`0x1D0000` | 150 / 72 | `0x2FC200`, 30,208 B |
| 05.79 | 11-11-02 | `0x12EE00` | `0x140000`–`0x1D0000` | 152 / 72 | `0x300C00`, 29,696 B |
| 05.87 | 23-01-03 | `0x12F200` | `0x140000`–`0x1D0000` | 152 / 72 | `0x301000`, 29,696 B |
| 06.07 | 17-06-03 | `0x12F800` | `0x140000`–`0x1D0000` | 152 / 72 | `0x301400`, 29,696 B |
| 06.33 | 28-11-03 | `0x130A00` | `0x140000`–`0x1D0000` | 153 / 72 | `0x301E00`, 29,696 B |
| 06.37 | 20-10-04 | `0x130B00` | `0x140000`–`0x1D0000` | 153 / 72 | `0x302000`, 29,696 B |
| 06.39 | 23-12-04 | `0x130C00` | `0x140000`–`0x1D0000` | 153 / 72 | `0x302000`, 29,696 B |

- All nine images are plain, with no encryption ([S13]) (H).
- The PPM base moved from `0x330000` to `0x340000`. A third-party table puts that change at 05.47 ([S18]) (M). It also lists PPM at `0x320000` for versions below 03.24.

---

## 2. DCT3 raw `.fls` files and full dumps

### 2.1 What `.fls` means

- For DCT3 it is flat bytes with no header ([S20]) (H).
- DCT4 also uses the `.fls` extension, for a different container ([S6]) (H). Do not rely on the extension.

| Size | Contents |
|---:|---|
| `0x1D0000` (1,900,544) | MCU + PPM, no permanent memory |
| `0x200000` (2,097,152) | Full 2 MB chip, including EEPROM/PMM area |
| `0x030000` | EEPROM/PMM area alone, belongs at offset `0x1D0000` |

MAME's 3310 entries show all three ([S17]) (H):

| MAME file | Size | CRC32 |
|---|---:|---|
| `3310_607_ppm_c.fls` | `0x200000` | `5743f6ba` |
| `3310 nr1 v5.79.fls` | `0x200000` | `26b4f0df` |
| `3310 v. 5.13 c.fls` | `0x1D0000` | `0f66d256` |
| `3310 virgin eeprom 003d0000.fls` | `0x030000` | `8393b1f7` |
| `nhm5ny06.390` (FIASCO) | `0x131161` | `5dfb1af7` |
| `nhm5ny06.39i` (FIASCO) | `0x90288` | `ec214ee4` |

SHA-1 values are in the same source file.

### 2.2 Full 2 MB map for ≥05.57

| Flash offset | CPU address | Contents |
|---|---|---|
| `0x000000` | `0x200000` | MCU image |
| `0x000022` | `0x200022` | MCU checksum, first copy |
| `0x000040` | `0x200040` | Entry point used by MAME after the boot ROM |
| `0x0001FC` | `0x2001FC` | Version block, 32 bytes |
| MCU end … `0x13FFFF` | | Not covered by the package's MCU stream |
| `0x140000` | `0x340000` | PPM pack |
| `0x1D0000`–`0x1FFFFF` | `0x3D0000`–`0x3FFFFF` | EEPROM emulation and PMM |

Sources: [S17], [S5], [S14], [S18] (H).

**Update packages do not contain the EEPROM/PMM area.** Package images stop at `0x1D0000` ([S14], [S16]) (H). A loader fed only a package must get or synthesise that area.

### 2.3 Header fields

| Offset | Size | Meaning | Conf. |
|---:|---:|---|---|
| `0x00` | 1 | `0x20` in every file one author saw | L ([S19]) |
| `0x22` | 2 | MCU checksum, big-endian | H ([S19], [S21]) |
| `0x24` | | First byte covered by the MCU checksum | H ([S19], [S21]) |
| `0x38` | 3 | Labelled "flash checksum" on a 3330 v4.16 | L ([S22]) |
| `0x1FC` | 32 | `V ` version, date, type, `(c) NMP.`, separated by `\n` | H ([S5]) |

- **Version block position:** at `0x1FC` in 102 of 193 DCT3 MCU images. Older builds hold it elsewhere, so a search is needed ([S5]) (H).
- **Version grammar:** `NN.NN`, ` N.NN` or `N.NNN`. The date is `DD-MM-YY`, or `DD-Mon-YY` on TDMA builds ([S5]) (H).

### 2.4 Checksums and repair

| Check | Algorithm | Stored at | Conf. |
|---|---|---|---|
| **MCU** | 16-bit sum of big-endian halfwords from `0x24` to end of MCU | `0x22`, and again at (end of PPM − 6) | M ([S21], [S19]) |
| **PPM chunk** | 32-bit sum of big-endian words over the chunk, excluding the checksum word | First word of each chunk | H ([S23], [S24]) |
| **Flash check ("fchk")** | XOR-style bit mixing of 2 bytes per `0x20`, from `0x40` to (end of PPM − 4), then XOR with a 32-bit constant | Last 4 bytes of MCU+PPM | M for shape; exact algorithm unknown |
| **FAID** | From fchk, IMEI/COBBA identity and tables | Not in the file; sent to the phone over MBUS | M ([S21], [S23]) |

**Flash check notes** ([S23]) (M)
- The original source was `fchk.c` by "Mr. Tek". It was not found online.
- The constant can be recovered by XORing the computed value with the stored value from several known-good files.
- Some builds use a "double" method. The post names 3330 v4.30/4.50 and 3310 v5.03/5.13.
- A firmware researcher in the thread says the DSP computes this check from bytes fed through shared RAM.

**Consequence for loaders** [INFERENCE]
- An unmodified retail image needs no repair.
- Repair matters only after patching, or after combining an MCU and a pack from different releases.

**Conflict:** NokiaPort labels the last six bytes as a 2-byte MCU checksum plus a 3-byte "PPM checksum" ([S22]). The forum thread gives a 4-byte flash check ([S23]). Two plus four bytes fits the stated six.

### 2.5 EEPROM area

- The frame begins `F0 F0 FF F8 00 01`, then `EEPROM`, three zero bytes, then identity data (seen on a 6210) ([S25]) (M).
- On that 6210 image, checksums cover offsets `0x26`–`0x143` and `0x146`–`0x279` ([S25]) (M).
- The active bank can move between `0x3E0000` and `0x3D0000` on the 8210. The 3310 uses the same protected range ([S20]) (M).
- On the 3310, documentation places the security code at logical offset `0x66C` ([S20]) (M).
- The area holds the phone's identity. Dumps should be treated as private.

### 2.6 KNK container

An old service-tool format wrapping raw flash. It has a 16-byte little-endian header with a `KNOK` identifier, CPU start address, type (1 partial, 2 full) and an 8-bit complement checksum in the low byte of the last word ([S20]) (M).

---

## 3. PPM language packs (same grammar on DCT3 and BB5)

### 3.1 Header

| Field | v0 (DCT3) | v1 (RM-561) |
|---|---|---|
| Header length | `0x2C` | `0x44` |
| Magic `+0` | `50 50 4D 00` big-endian | `00 4D 50 50` little-endian |
| Banner | `+4`, `0x24` bytes | `+4`, `0x3C` bytes |
| Pack letters | `+0x28`, 4 bytes | `+0x40`, 4 bytes |

Source: [S24] (H). ngfxe selects v1 when the `u32` at `+0x34` is 0 or `FFFFFFFF`.

### 3.2 Chunks

| Offset | Size | Field |
|---:|---:|---|
| `+0` | 4 | Checksum, 0 = absent |
| `+4` | 4 | Length of the whole chunk |
| `+8` | 4 | Tag |
| `+0xC` | 8 | Id or version string |
| `+0x14` | … | Sub-entries |

- Chunks are aligned to 4 bytes.
- **Checksum:** 32-bit sum of words from `+4` to the end.
- **Sub-entry:** `u32 id | u32 length | 4-byte name | 4-byte flags | body`. It ends with id 0, length `0x10`.
- The list ends with a `DUMFILE` chunk.
- 11,573 chunk sums verified over 1,685 windows.

Source: [S24] (H).

**DCT3 chunk tags:** `LPCS`, `GSMC`, `FONT`, `TEXT`, `AORD`, `TONE`, `PLMN`, `LDB` ([S22], [S26]) (M).

**Little-endian packs:** tags appear byte-reversed. RM-561 shows `TXET` for `TEXT` ([S8]) (H).

**Text strings** (DCT3) ([S23]) (M)
- Each language section starts with an encoding word: `0800 0000` for 8-bit, `8800 0000` for Unicode.
- A table of one-byte string lengths follows, ended by `FF`.
- The strings come next, padded to 4 bytes.

---

## 4. BB5 packages for RM-561

### 4.1 Package chain

`CareDP .exe` → launcher and InstallShield set → 7z-format `archive.dpc` → loose files ([S27]) (H).

| Layer | Structure |
|---|---|
| Launcher ([S28]) | Overlay `u32le L`, `L` bytes of obfuscated settings, then an MS-CAB (InstallShield 6/7 style) |
| InstallShield set ([S11]) | `data1.hdr` plus volumes, 32 KiB DEFLATE chunks, MD5 per file |
| `.dpc`, S40 Care packages ([S27]) | An ordinary 7z file (`37 7A BC AF 27 1C`) |
| `.dpc`, S60 packages ([S29]) | 5 bytes LZMA1 properties, `u32le` count, directory, one raw LZMA1 stream |

- The launcher description covers the archive packages generally. ngfxe does not say which launcher family the RM-561 files use.
- `predeftool` mentions newer "DotNetInstaller" packages that need separate handling ([S30]) (M).

### 4.2 Files in a package

| File | Meaning |
|---|---|
| `rm561__09.98.mcusw` | Core: boot, MCU and DSP partitions |
| `rm561__09.98.ppm_<xx>` | Language pack |
| `rm561__09.98.image_<xx>_<colour/variant>` | Content (user file system) |
| `*.vpl` | XML packing list: product code, versions, files, CRC-32 |
| `*.dcp` | A **zip** with product and variant configuration XML, and the [root certificates](2027-01-01-rm561-signed-games.md) of a new phone |
| `*_signature.bin` | XML with hex signatures for the VPL, DCP and signed files |
| `*.spr` | "SimpleProdVerReference" |
| `ccc_*.bin`, `hwc_*.bin` | "CccCmt" and "HwcTemplateCmt", signed |
| `*_simlock.bin` | "SimLock", signed, optional |
| `wmdrm_*.bin` | DRM template, optional |
| `*_sd_*.fpsimage` | Memory card content, optional |

Sources: [S27], [S31], [S32] (H).

**VPL layout:** `VariantPackingList/Variant/FileList/File` with `Name`, `FileType`, `FileSubType` (`Mcu`, `Ppm`, `Content`, …), `Signed`, `Optional` and `Crc`. The CRC is a standard CRC-32 of the named file ([S27]) (H).

In the RM-561 VPL, `mcusw`, `ppm` and `image` are marked `Signed=false`. Signatures cover the VPL, DCP, SPR, simlock, CCC, HWC and DRM files ([S31], [S32]) (H).

### 4.3 Archive.org listings

**A. `Nokia_BB5_firmwares` → `non-Symbian/2700c RM-561.zip`** ([S33], [S16b])
- 2,833,237,841 bytes, MD5 `c4cb125b6ed75ac948772b303277d342`, 55 files, access restricted (H).
- The member list returned HTTP 403 here.
- ngfxe's catalogue counts 55 packages with MCU versions 07.15 to 09.98 (H).
- Three member names are public ([S7b]) (H):

| Member | Size | MCU versions |
|---|---:|---|
| `rm561_CareDP_10.1_OperatorDP.exe` | 184,758,401 | 07.15, 07.80, 09.80 |
| `rm561_CareDP_13.00_NDT_09.98.exe` | 69,339,854 | 09.98 |
| `rm561_CareDP_13.17_OperatorDP.exe` | 27,229,553 | 09.98 |

- So the zip holds Windows installers, not loose `mcusw` files. The other 52 names were not found.

**B. `n_2700-rm-561-9.98.zip`** — public and listable ([S9], [S34]) (H)
- `N_2700 (RM-561) 9.98.zip`, 36,306,175 bytes, MD5 `622a22412636b3521f2218958e4ab323`.
- It is a third-party repack, uploaded in 2021.

| Member | Size | CRC-32 in the VPL |
|---|---:|---|
| `rm561__09.98.mcusw` | 20,350,345 | `BD0153C4` |
| `rm561__09.98.ppm_mh` | 6,533,395 | `1E1BA0C3` |
| `rm561__09.98.image_mh_blac` | 8,267,312 | `F1F0E6A7` |
| `rm561__09.98_006.image_mh_ctv_in_v3_9b0g7` | 8,267,312 | not read |
| `rm561__09.98_009.image_mh_ctv_in_v4_88814` | 8,398,536 | not read |
| `RM561_0579811_09.98_032.{dcp,vpl,_signature.bin}` | 29,174 / 3,430 / 2,566 | |
| `RM561_0588814_09.98_009.{dcp,vpl,_signature.bin}` | 29,956 / 3,569 / 2,597 | |
| `RM561_059B0G7_09.98_006.{dcp,vpl,_signature.bin}` | 29,186 / 3,497 / 2,566 | |

- The `mcusw` size equals ngfxe's catalogued 09.98 core, SHA-256 `f19e2558a01e4b5f53179c3630fadaa8c5a259676fa2ab52ee629ee711be4960` ([S7b]). The archive copy itself was not hashed here.
- The optional simlock, CCC, HWC, SPR, DRM and memory-card files named in the VPL are absent from the listing.

**C. Not useful as retail references**
- `Rm56109.97AndroidByNextg` is a modified 09.97 image ([S35]) (M).
- `RM561ByNovaldiAdji` holds a zero-byte RAR ([S37]) (H).

### 4.4 How Phoenix and Care Suite files relate to `mcusw`

- Installing a data package places the product files under `C:\Program Files\Nokia\Phoenix\Products` or `C:\Program Files\Common Files\Nokia\DataPackage\Products` ([S38]) (H).
- An RM-561 flashing log reads `…\Phoenix\Products\RM-561\rm561__09.98.mcusw` directly ([S39]) (H).
- **So the "saved" product files are the `mcusw`/`ppm`/`image` files themselves**, not a re-encoded format.
- That log also saves an `.rpl` backup. It holds per-phone certificates and keys (NPC, CCC, HWC and so on), not flash contents ([S39]) (H).
- No public description was found of a raw 64 MB RM-561 NOR dump or its file format.

---

## 5. The BB5 `0xB2` container (`mcusw`, `ppm_*`, `image_*`)

### 5.1 File header

| Offset | Size | Field |
|---:|---:|---|
| `+0` | 1 | Type `0xB2` |
| `+1` | 4 | `L`, big-endian, counted from `+5` |
| `+5` | 4 | Token count, big-endian |
| `+9` | … | Tokens: id, length, data |
| `5+L` | … | First record |

Source: [S40] (H).

**Checks against public data** [INFERENCE]
- The flashing log's "Entry Point" values are `0x5047`, `0x00B6` and `0x00C8` ([S39]). They equal `5+L`: the 09.97 `mcusw` has `L = 0x5042` ([S8]).
- `image_mh_blac`: 200 + 504 × (19 + 16,384) = 8,267,312, the exact listed size.

**Token length width** ([S40]) (H)
- One byte by default.
- `EE` and `F3`: two bytes, big-endian.
- `FA`: a zero byte, then a four-byte big-endian length.
- With these rules all 5,793 distinct B2 files parse exactly.
- Other container types (`A2`, `B0`, `B1`, `B3`) have further exceptions.

**Useful tokens** ([S41]) (H)

| Id | Meaning |
|---|---|
| `C2` | Platform string, `BB5` |
| `C3` | Flash algorithm: `BB5 ALGORITHM` (NOR) or `XSR 1.x` (OneNAND) |
| `C8` | Erase areas |
| `D4` | Supported hardware |
| `E6` | Unix time, big-endian |
| `F3`, `FA` | Embedded loader and algorithm |
| `F4` | Builder text |
| `F7` | Record count |

**Erase areas (`C8`)**
- Structure: count, then `0x12 | length | asic | device | index | (u32be start, u32be end inclusive)…` ([S41]) (H).
- lori47's report reads these as `u16` pairs in 64 KiB units ([S8]).
- The flashing log prints full 32-bit inclusive ranges, including sub-64 KiB ones ([S39]). This supports the `u32` reading.

### 5.2 Records

Common frame: `ctype | 01 | block type | n | body[n] | header checksum`, then the payload directly ([S42]) (H).

**NOR data record, `54 01 17 0E`** (19-byte header):

| Offset | Size | Field |
|---:|---:|---|
| `+0` | 4 | `54 01 17 0E` |
| `+4` | 3 | ASIC, device, index (`00 00 00` = CMT, NOR, 0) |
| `+7` | 2 | Data checksum, big-endian |
| `+9` | 1 | `01` |
| `+0xA` | 4 | Data length, big-endian |
| `+0xE` | 4 | Flash address, big-endian |
| `+0x12` | 1 | Header checksum |

**Certificate record, `5D 01 27 2D`:**

| Offset | Size | Field |
|---:|---:|---|
| `+4` | 20 | Key digest |
| `+0x18` | 12 | Partition name |
| `+0x24` | 3 | ASIC, device, index |
| `+0x27` | 2 | Data checksum |
| `+0x29` | 4 | Data length |
| `+0x2D` | 4 | Flash address |

**Other record types**
- `5D`/`28`: like `27`, plus a second 20-byte digest. Used for `PAPUBKEYS`.
- `54`/`2E`: named user area (S60).
- `54`/`30`: address is a byte offset inside a FAT volume. Used by NAND S40 phones such as X3-00, not RM-561.

**Checksums**
- Header: ones' complement of the byte sum from `+1`.
- Data: XOR of big-endian 16-bit words.

Sources: [S42], [S43] (H).

### 5.3 Repeated partitions

- One partition can appear once per root-key hierarchy, between one and six times ([S43]) (H).
- In RM-561 09.97 each named image appears **three times at the same address**. For the large ones, the first two copies are only `0x400` bytes ([S8]) (H).
- A reader that takes the first match gets a header stub. lori47's report records this failure in the original c3emu parser ([S8]) (H).
- The rule a real phone uses to choose a copy is not documented (see Open questions).

### 5.4 Partition header

Little-endian words at the start of each certified partition ([S44], [S8]).

| Offset | Field | Conf. |
|---:|---|---|
| `+0x00` | Magic `0x809795A3` | H |
| `+0x0C` | Unix time | M |
| `+0x1C` | First byte hashed | H |
| `+0x20` | Last byte hashed, inclusive; 0 = a hash table is used | H |
| `+0x24` | SHA-1 of that range | H |
| `+0x148` | Entry offset | H |
| `+0x158` | Name: `CMCU`, `CDSP`, `NOLO` | H |
| `+0x164` | Load base, or 0 | M |
| `+0x350`–`0x3CF` | 128-byte signature | M |

- **SHA-1 quirk:** from mid-2009, bit 7 of the first hash byte is inverted ([S44]) (H).
- **Hash table form:** 28-byte entries of `u32le start, u32le last, SHA-1` ([S44]) (H).
- 1,437 of 1,437 digests verified in ngfxe's corpus (H).
- ngfxe reports signatures as unverifiable. No public RSA verification was found.

**Other magics** ([S8]) (H): KEYS `0x337D3C19`, PRIMAPP `0x5A991032`, PAPUBKEYS `UPAP`.

**Encryption and compression**
- All four RM-561 builds read by ngfxe are plain ([S7b]) (H).
- Compressed partitions exist on some BB5 products. Their names carry `*`, and the data is raw DEFLATE ([S44]) (H). None were reported for RM-561.

---

## 6. RM-561 NOR map (64 MB)

Flash part in one phone's log: manufacturer `0089`, device `8982`, 64 MB ([S39]) (M).

### 6.1 Regions

From the project's 09.97 analysis ([S8]), cross-checked with the 09.98 flashing log ([S39]).

| Flash offset | Size in file | Contents | Source file |
|---:|---:|---|---|
| `0x0000400` | `0xA0` | Boot/TOC marker | mcusw |
| `0x0020000` | | NPC (`0x5000`) | per phone |
| `0x0025000` | | HWC (`0x5000`) | per phone |
| `0x002A000` | | R&D (`0x6000`) | per phone |
| `0x0030000` | | CCC (`0x10000`) | per phone |
| `0x0040000` | `0x240` | TOC | mcusw |
| `0x00402C0` | `0x4040` | NOLO | mcusw |
| `0x00452C0` | `0x580` | KEYS | mcusw |
| `0x00472C0` | `0x600` | PRIMAPP | mcusw |
| `0x00492C0` | `0xEA40` | PASUBTOC | mcusw |
| `0x00582C0` | `0x600` | PAPUBKEYS | mcusw |
| `0x00592C0` | `0x4C0` | NOR_DATA_CF | mcusw |
| `0x0060000` | `0x4B340` | UPDAPP | mcusw |
| `0x00BF000` | | SUSD (`0x1000`) | not in package |
| `0x0140000` | `0x1151B00` | MCUSW | mcusw |
| `0x1380000` | `0x18B480` | DSP0 | mcusw |
| `0x1520000` | `0x51B4C0` | PPM (partition `0x8A0000`) | ppm |
| `0x1DC0000`–`0x215FFFF` | | User area | erased by the image file, not written |
| `0x2160000` | `0xAC0000` | Content (partition to `0x3FBFFFF`) | image |

File sizes vary by version and variant. H for 09.97.

**Erase ranges from the 09.98 log** ([S39]) (H)

| File | Ranges |
|---|---|
| mcusw | `00000000-000006BF`, `000006C0-0001FFFF`, `00040000-000BFFFF`, `000C0000-0013FFFF`, `00140000-0137FFFF`, `01380000-0151FFFF` |
| ppm | `01520000-01DBFFFF` |
| image | `01DC0000-0215FFFF`, `02160000-03FBFFFF` |

- Flashing never erases `0x20000`–`0x3FFFF`. That matches the per-phone certificate area above.
- `0x3FC0000` upwards is not erased either. The 09.97 NOR_DATA_CF records mention `0x3FC0000` and `0x3FE0000` ([S8]).

**Loader consequence** [INFERENCE]
- The three files do not form a complete flash. NPC, HWC, R&D, CCC, SUSD, the user area and the top 256 KiB must come from a dump or be left erased or synthesised.

### 6.2 TOC

- 32-byte entries: `u32le offset` relative to the TOC, `u32le size`, two words, `u32le load address`, 12-byte name.
- Ends at an all-`FF` or zero entry.
- All RM-561 load addresses are zero. MCUSW runs in place at virtual `0xF0100000`, entry `0xF01003D0`.

Source: [S8] (H).

The TOC location varies by product (`0x40000` here, `0xA0000` on X3-00), so ngfxe finds it by structure ([S44], [S45]) (H).

### 6.3 The content image: two readings

**Reading A, linear FAT.** The existing 09.97 analysis finds this 16-byte header at `0x2160000`, then a FAT16 boot sector at `+0x10`:

`F0 F0 01 00 00 FF 00 00 F0 FF FF FF 00 00 00 00`

The volume has 512-byte sectors and 60,736 sectors. The report treats it as linear ([S8]).

**Reading B, sector store.** ngfxe documents a Nokia NOR sector store in 64 KiB blocks, measured on a big-endian 3220 ([S46]):

| Part | Layout |
|---|---|
| Block header (8 B) | `F0F0`, `0001`, status, erase count |
| 126 slots of 520 B | status, `FFFF`, `u32` sector number, 512 data bytes |
| Block end (8 B) | `FF` × 6, `F0F0` |

**Evidence for B** [INFERENCE] (strong)
- Read as little-endian, the 16 bytes decode exactly: block `F0F0`, `0001`, status `FF00` (full), erase count 0; slot status `FFF0` (live), `FFFF`, sector 0. The boot sector then follows at `+0x10`.
- Two independent MIT-licensed extractors decode BB5 S40 images this way. They look for `F0 FF FF FF`, a little-endian 32-bit sector index, then 512 bytes ([S47], [S48]) (H).
- The partition is 486 blocks × 126 slots = 61,236 slots, slightly more than the 60,736 sectors.
- ngfxe's package notes describe S40 content images as "a little-endian CNT" ([S27]).

**How to settle it:** under reading B, offset `0x210` of the content data holds the next slot header, `F0 FF FF FF` plus a sector number.

**Settled 2026-12-27:** reading B, but with 128 KiB blocks of 252 slots. With that the FAT volume and
the JAR files in it read back without errors ([boot log](../bringup/rm561-boot-log.md)).

**Practical effect**
- Copying the image to flash is the same in both cases, because the firmware does its own translation.
- Any host-side reading or editing of the FAT volume needs the sector map.

**Slot status values** ([S46]) (H for the 3220): `FFFF` free, `FFFC` being written, `FFF0` live, `FFC0` being replaced, `FF00` dead, `FF30` given up.

---

## 7. Existing parsers

### 7.1 Worth reading

`FT` = `src/firmware-tools/libs` in ngfxe.

| Project | Licence | Files | Notes |
|---|---|---|---|
| **ngfxe** (Rust) | MPL-2.0 ([S49]) | `FT/formats/ngfxe-fmt-phoenix/src/{fiasco,header,record,sum}.rs`, `…/bb5/{certs,hash,images,structure}.rs` | Main reference for FIASCO and BB5 |
| | | `FT/formats/ngfxe-fmt-ppm/src/` | PPM, both byte orders |
| | | `FT/formats/ngfxe-fmt-cnt/src/lib.rs` | NOR sector store |
| | | `FT/formats/ngfxe-fmt-installer/src/{freeman,wise,winzip,pftw,isc,mscf}.rs` | Installers |
| | | `FT/formats/ngfxe-fmt-dp/src/{dct3,care,dpc}.rs` | INI, VPL, DCP, `.dpc` |
| | | `FT/image/ngfxe-fw-mcu/src/dct3.rs` | Version block |
| | | `tests/golden/{dct3-corpus,dct3-images}.tsv` | Expected results per file |
| **lori47 fork of c3emu** (Rust) | GPL-3.0-or-later | `crates/c3emu/src/{fpsx,bb5,content,layout}.rs`, `research/rm561-2700/common.py`, `tools/inspect_firmware.py` | RM-561 specific |
| **c3emu** (Rust) | GPL-3.0 | `crates/c3emu/src/fpsx.rs` | Origin of the above ([S50]) |
| **Taurus** (C++, Python tools) | GPL-3.0-or-later | `docs/firmware.md`, `tools/mcusw.py`, `tools/cnt_image.py` | X3-00, NAND layout |
| **EKA2L1** (C++) | GPL-3.0-or-later | `src/emu/loader/src/fpsx.cpp`, `include/loader/fpsx.h`, `src/tools/fpsxdump/src/main.cpp` | Symbian oriented |
| **saur0n/unpacker** (C++) | GPL-3.0 | `fpsx.cpp` | |
| **NokiaCooker** (C#) | GPL-3.0 | `FwFile.cs`, `Firmware/` | Symbian firmware editor ([S51]); not read in depth |
| **predeftool** (Python) | MIT | `extract.py` | S40 DCT4 and BB5 content |
| **S40ImageExtractor** (Python) | MIT | `main.py` | More BB5 content variants |
| **MAME** (C++) | BSD-3-Clause | `src/mame/nokia/nokia_3310.cpp` | ROM layout and hashes, no container parser |

### 7.2 Documentation only

| Project | Licence | Rule |
|---|---|---|
| `djr-747/nokia-dct3-esp32-service-tool` | GPL-2.0 | Read `docs/{native,store,eeprom}.md` only. **Do not open** `native/{fiasco,images,core,provision,eeprom}.cpp` |
| `djr-747/nokia-dct3-emulator` | GPL-2.0 | Same rule |
| TriX (g3gg0) | No licence found | Facts only, no copying |

### 7.3 Known defects in existing code

| Project | Defect |
|---|---|
| c3emu / lori47 `fpsx.rs` | Treats every token length as one byte; returns the first partition copy; comment calls the XOR checksum CRC16 |
| EKA2L1 `fpsx.cpp` | Magic check joined with `&&`, so it never rejects a file; aligns data to 512 bytes, which does not match the B2 rule above |
| EKA2L1 `fpsxdump` | Drops leading zero bytes from the first data block, which can shift the output |
| Taurus and lori47 tools | Do not verify record checksums |
| predeftool / S40ImageExtractor | Assume fixed 16 KiB payloads and search for slot markers, so payload bytes can match by accident |

Sources: [S52], [S53], [S54], [S47], [S48] (H, by reading the code).

### 7.4 Legacy closed tools

- **DCT3:** PPM Manager, nFree and kNok are named as checksum tools ([S21]). NokiX also appears in the older documents (M).
- **DCT4/TIKU:** PPModd is a PPM editor from g3gg0 ([S55]) (M).
- **S40 content on BB5:** covered by the two MIT Python tools above.
- **"nepo" and "sk-rd":** searches found no matching project, format description or source.

---

## 8. Open questions

**DCT3**
1. Exact flash-check algorithm, its constant, and the "double" variant used by 3310 05.03/05.13.
2. Full FAID inputs and tables.
3. Where the MCU checksum ends when the MCU stream stops before the PPM base. No source defines "end of MCU" for ≥05.57.
4. Meaning of the 3 bytes at `0x38`.
5. Whether 3310 firmware boots with an erased EEPROM area. No package supplies this area.
6. Installer family of `mcu557install.exe`.

**BB5 / RM-561**
7. Confirm the content sector store by checking bytes at `0x210` (§6.3).
8. Which of the three partition copies a retail phone uses, and how the key digest selects it.
9. Meaning of tokens `C9`, `CD`–`CF`, `D1`, `EB`, `EC`, `F0`, `F2`, `F5`, `F6`. `D1` and `CD`–`CF` appear to be speed settings.
10. Exact rule for `F7`, which can be off in files that contain `EC`.
11. Meaning of partition header word `+0x154`.
12. Signature algorithm and root keys.
13. Contents of NPC, HWC, CCC, R&D, SUSD and the top 256 KiB on a retail phone.
14. Format of the user area at `0x1DC0000`–`0x215FFFF`.
15. Whether `ccc_*.bin` and `hwc_*.bin` package files are written to flash unchanged. The package files are templates or per-product-code data; the phone's own certificates include its public ID.

**Sourcing**
16. Names of the other 52 files in `2700c RM-561.zip`.
17. Any public raw 64 MB RM-561 dump, and the raw dump formats of JAF, ATF or Cyclone.
18. What "nepo" and "sk-rd" refer to.

---

## 9. Blocked URLs

| URL | Result |
|---|---|
| `https://archive.org/download/Nokia_BB5_firmwares/non-Symbian%2F2700c%20RM-561.zip/` | HTTP 403, item is restricted |
| `https://nokiafree.org/forums/archive/index.php/t-1051.html` ("FAID calculation source!") | HTTP 403, Cloudflare |
| `http://nokiafree.org/forums/download.php?file=fchk.c&phone=Nokia/sources/` | HTTP 403 (noted in an earlier report) |
| `https://api.github.com/…` (repository trees) | HTTP 403 |
| `https://data.jsdelivr.com/…/defteame/ngfxe` | HTTP 403; raw.githubusercontent.com works |

---

## 10. Source URLs

`NG` = `https://raw.githubusercontent.com/defteame/ngfxe/main`

| Key | URL | Used for |
|---|---|---|
| S1 | [ngfxe freeman.rs][S1] | Freeman installers |
| S2 | [ngfxe wise.rs][S2] | Wise installers |
| S3 | [ngfxe dct3-corpus.tsv][S3] | 3310 package families, counts, MD5 |
| S4 | [ngfxe fiasco.rs][S4] | FIASCO block format |
| S5 | [ngfxe fw-mcu dct3.rs][S5] | Version block, flash base |
| S6 | [ngfxe Phoenix README][S6] | Container family |
| S7 | [ngfxe sum.rs][S7] | Checksums |
| S7b | [ngfxe RM-561 builds.yaml][S7b] | RM-561 builds and packages |
| S8 | [lori47 rm561-analysis.md][S8] | RM-561 09.97 layout |
| S9 | [archive.org public RM-561 zip listing][S9] | 09.98 file list |
| S10 | [ngfxe installer lib.rs][S10] | Installer family overview |
| S11 | [ngfxe isc.rs][S11] | InstallShield sets |
| S12 | [archive.org DCT3 metadata][S12] | Package sizes, MD5 |
| S13 | [ngfxe 3310 builds.yaml][S13] | 3310 builds |
| S14 | [ngfxe dct3-images.tsv][S14] | 3310 extents |
| S15 | [ngfxe fmt-dp dct3.rs][S15] | Market INI, `.pp` |
| S16 | [ngfxe 3310 facts.yaml][S16] | Erase limits, contents |
| S16b | [ngfxe RM-561 facts.yaml][S16b] | Package counts |
| S17 | [MAME nokia_3310.cpp][S17] | ROM sizes and hashes |
| S18 | [nokia-tuning.net flash addresses][S18] | DCT3 region table |
| S19 | [NokiaPort MCU page][S19] | MCU header, checksum |
| S20 | [djr-747 native.md][S20], [store.md][S20b], [eeprom.md][S20c] | DCT3 image docs (GPL-2, docs only) |
| S21 | [nokiafree FAID and checksum thread][S21] | DCT3 checksums |
| S22 | [NokiaPort checksum page][S22] | DCT3 checksums |
| S23 | [nokiafree 3310 PPM checksum thread][S23] | PPM sums, flash check |
| S24 | [ngfxe PPM model.rs][S24] | PPM grammar |
| S25 | [NokiaPort EEPROM page][S25] | EEPROM frame |
| S26 | [NokiaPort PPM page][S26] | DCT3 PPM chunks |
| S27 | [ngfxe care.rs][S27] | Care packages and manifests |
| S28 | [ngfxe pftw.rs][S28] | Launcher overlay |
| S29 | [ngfxe dpc.rs][S29] | `.dpc` archives |
| S30 | [predeftool repository][S30] | Installer notes, licence |
| S31 | [RM-561 09.98 VPL][S31] | Files, CRC-32 |
| S32 | [RM-561 09.98 signature file][S32] | Signed files |
| S33 | [archive.org BB5 metadata][S33] | `2700c RM-561.zip` |
| S34 | [archive.org public RM-561 metadata][S34] | Hashes |
| S35 | [archive.org modified 09.97][S35] | Modified image |
| S36 | [0xFFFF repository][S36] | Maemo FIASCO |
| S37 | [archive.org empty RM-561 item][S37] | Empty item |
| S38 | [Nokia Care Suite user guide 3.0][S38] | Install paths |
| S39 | [ATF RM-561 flashing log][S39] | Erase ranges, header values |
| S40 | [ngfxe header.rs][S40] | `0xB2` header, tokens |
| S41 | [ngfxe kb tokens.rs][S41] | Token meanings |
| S42 | [ngfxe record.rs][S42] | Records |
| S43 | [ngfxe bb5.rs][S43] | BB5 records and copies |
| S44 | [ngfxe bb5/certs.rs][S44], [hash.rs][S44b] | Partition header, hashes |
| S45 | [Taurus firmware.md][S45] | X3-00 layout |
| S46 | [ngfxe fmt-cnt lib.rs][S46] | NOR sector store |
| S47 | [predeftool extract.py][S47] | BB5 content decoding |
| S48 | [S40ImageExtractor main.py][S48] | BB5 content decoding |
| S49 | [ngfxe LICENSING.md][S49] | Licence |
| S50 | [c3emu repository][S50] | Parser origin |
| S51 | [NokiaCooker source][S51] | Licence, files |
| S52 | [lori47 fpsx.rs][S52] | Parser defects |
| S53 | [EKA2L1 fpsx.cpp][S53] | Parser defects |
| S54 | [EKA2L1 fpsxdump main.cpp][S54] | Parser defects |
| S55 | [PPModd thread][S55] | Legacy tool |
| S56 | [saur0n unpacker fpsx.cpp][S56] | Parser |

[S1]: https://raw.githubusercontent.com/defteame/ngfxe/main/src/firmware-tools/libs/formats/ngfxe-fmt-installer/src/freeman.rs
[S2]: https://raw.githubusercontent.com/defteame/ngfxe/main/src/firmware-tools/libs/formats/ngfxe-fmt-installer/src/wise.rs
[S3]: https://raw.githubusercontent.com/defteame/ngfxe/main/tests/golden/dct3-corpus.tsv
[S4]: https://raw.githubusercontent.com/defteame/ngfxe/main/src/firmware-tools/libs/formats/ngfxe-fmt-phoenix/src/fiasco.rs
[S5]: https://raw.githubusercontent.com/defteame/ngfxe/main/src/firmware-tools/libs/image/ngfxe-fw-mcu/src/dct3.rs
[S6]: https://raw.githubusercontent.com/defteame/ngfxe/main/src/firmware-tools/libs/formats/ngfxe-fmt-phoenix/README.md
[S7]: https://raw.githubusercontent.com/defteame/ngfxe/main/src/firmware-tools/libs/formats/ngfxe-fmt-phoenix/src/sum.rs
[S7b]: https://raw.githubusercontent.com/defteame/ngfxe/main/src/product-catalog/data/bb5/2700-classic-rm561/builds.yaml
[S8]: https://raw.githubusercontent.com/lori47/nokia-series40-emulator/main/docs/reports/rm561-analysis.md
[S9]: https://archive.org/download/n_2700-rm-561-9.98.zip/N_2700%20%28RM-561%29%209.98.zip/
[S10]: https://raw.githubusercontent.com/defteame/ngfxe/main/src/firmware-tools/libs/formats/ngfxe-fmt-installer/src/lib.rs
[S11]: https://raw.githubusercontent.com/defteame/ngfxe/main/src/firmware-tools/libs/formats/ngfxe-fmt-installer/src/isc.rs
[S12]: https://archive.org/metadata/Nokia_DCT3_firmwares
[S13]: https://raw.githubusercontent.com/defteame/ngfxe/main/src/product-catalog/data/dct3/3310-nhm5/builds.yaml
[S14]: https://raw.githubusercontent.com/defteame/ngfxe/main/tests/golden/dct3-images.tsv
[S15]: https://raw.githubusercontent.com/defteame/ngfxe/main/src/firmware-tools/libs/formats/ngfxe-fmt-dp/src/dct3.rs
[S16]: https://raw.githubusercontent.com/defteame/ngfxe/main/src/product-catalog/data/dct3/3310-nhm5/facts.yaml
[S16b]: https://raw.githubusercontent.com/defteame/ngfxe/main/src/product-catalog/data/bb5/2700-classic-rm561/facts.yaml
[S17]: https://raw.githubusercontent.com/mamedev/mame/master/src/mame/nokia/nokia_3310.cpp
[S18]: http://www.nokia-tuning.net/index.php?s=flashadress
[S19]: https://nokiaport.de/RE/?p=mcu
[S20]: https://raw.githubusercontent.com/djr-747/nokia-dct3-esp32-service-tool/main/docs/native.md
[S20b]: https://raw.githubusercontent.com/djr-747/nokia-dct3-esp32-service-tool/main/docs/store.md
[S20c]: https://raw.githubusercontent.com/djr-747/nokia-dct3-esp32-service-tool/main/docs/eeprom.md
[S21]: https://web.archive.org/web/20040904203650/http://nokiafree.org/forums/archive/index.php/t-4791.html
[S22]: https://nokiaport.de/RE/?p=checksum
[S23]: https://web.archive.org/web/20041130140326/http://nokiafree.org/forums/archive/index.php/t-36406-howto_calc_3310_ppm_checksum.html
[S24]: https://raw.githubusercontent.com/defteame/ngfxe/main/src/firmware-tools/libs/formats/ngfxe-fmt-ppm/src/model.rs
[S25]: https://nokiaport.de/RE/?p=eeprom
[S26]: https://nokiaport.de/RE/?p=ppm
[S27]: https://raw.githubusercontent.com/defteame/ngfxe/main/src/firmware-tools/libs/formats/ngfxe-fmt-dp/src/care.rs
[S28]: https://raw.githubusercontent.com/defteame/ngfxe/main/src/firmware-tools/libs/formats/ngfxe-fmt-installer/src/pftw.rs
[S29]: https://raw.githubusercontent.com/defteame/ngfxe/main/src/firmware-tools/libs/formats/ngfxe-fmt-dp/src/dpc.rs
[S30]: https://github.com/gtrxAC/predeftool
[S31]: https://archive.org/download/n_2700-rm-561-9.98.zip/N_2700%20%28RM-561%29%209.98.zip/Nokia%202700%20%28RM-561%29%209.98%2FRM-561%2FRM561_0579811_09.98_032.vpl
[S32]: https://archive.org/download/n_2700-rm-561-9.98.zip/N_2700%20%28RM-561%29%209.98.zip/Nokia%202700%20%28RM-561%29%209.98%2FRM-561%2FRM561_0579811_09.98_032_signature.bin
[S33]: https://archive.org/metadata/Nokia_BB5_firmwares
[S34]: https://archive.org/metadata/n_2700-rm-561-9.98.zip
[S35]: https://archive.org/metadata/Rm56109.97AndroidByNextg
[S36]: https://github.com/pali/0xFFFF
[S37]: https://archive.org/metadata/RM561ByNovaldiAdji
[S38]: https://archive.org/stream/phoenix_service_sw_a12_2003_50_7_36-Feb10-085637/CareSuite/CareSuiteUserGuide3_0_djvu.txt
[S39]: https://electronicstrick.blogspot.com/2015/08/nokia-2700-rm-561-flashing-with-atf.html
[S40]: https://raw.githubusercontent.com/defteame/ngfxe/main/src/firmware-tools/libs/formats/ngfxe-fmt-phoenix/src/header.rs
[S41]: https://raw.githubusercontent.com/defteame/ngfxe/main/src/firmware-tools/libs/foundation/ngfxe-fw-kb/src/tokens.rs
[S42]: https://raw.githubusercontent.com/defteame/ngfxe/main/src/firmware-tools/libs/formats/ngfxe-fmt-phoenix/src/record.rs
[S43]: https://raw.githubusercontent.com/defteame/ngfxe/main/src/firmware-tools/libs/formats/ngfxe-fmt-phoenix/src/bb5.rs
[S44]: https://raw.githubusercontent.com/defteame/ngfxe/main/src/firmware-tools/libs/formats/ngfxe-fmt-phoenix/src/bb5/certs.rs
[S44b]: https://raw.githubusercontent.com/defteame/ngfxe/main/src/firmware-tools/libs/formats/ngfxe-fmt-phoenix/src/bb5/hash.rs
[S45]: https://raw.githubusercontent.com/thorstenduval/Taurus/main/docs/firmware.md
[S46]: https://raw.githubusercontent.com/defteame/ngfxe/main/src/firmware-tools/libs/formats/ngfxe-fmt-cnt/src/lib.rs
[S47]: https://raw.githubusercontent.com/gtrxAC/predeftool/main/extract.py
[S48]: https://raw.githubusercontent.com/protopych/S40ImageExtractor/main/main.py
[S49]: https://raw.githubusercontent.com/defteame/ngfxe/main/LICENSING.md
[S50]: https://github.com/androettop/c3emu
[S51]: https://github.com/IlSocio/Symbian-NokiaCooker-Win
[S52]: https://raw.githubusercontent.com/lori47/nokia-series40-emulator/main/crates/c3emu/src/fpsx.rs
[S53]: https://raw.githubusercontent.com/EKA2L1/EKA2L1/master/src/emu/loader/src/fpsx.cpp
[S54]: https://raw.githubusercontent.com/EKA2L1/EKA2L1/master/src/tools/fpsxdump/src/main.cpp
[S55]: https://forum.gsmhosting.com/vbb/f83/ppmodd-public-release-619755
[S56]: https://raw.githubusercontent.com/saur0n/unpacker/master/fpsx.cpp