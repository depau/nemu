# Phone profiles

One KDL file per phone model. A profile states hardware facts: which components exist, where they sit and their fixed parameters. Behaviour lives in Rust component code. The reasoning is in [phones-as-data.md](../phones-as-data.md).

`nemu_profile::load` parses these files and rejects unknown nodes, out-of-range addresses and invalid tags.

## Evidence tags

| Tag | Meaning |
|---|---|
| `evidence="H"` | Confirmed by two or more sources |
| `evidence="M"` | Single source |
| `evidence="I"` | Inferred, or a placeholder that nothing confirms |

No tag means the fact is structural, not research-derived. Say in a comment where a fact comes from, and record conflicts between sources there too.

## Syntax

```kdl
model name="RM-561" family="rap" alias="2700c-2" firmware="09.98" {
    entry 0xF01003D0 evidence="H"
    certificate "NOLO" flash-addr=0x402C0 size=0x400 copies=3 evidence="H"
    component "lcd" evidence="H" base=0x20022200 width=240 {
        status-offset 0x08 evidence="M"
    }
}
```

- `entry`: virtual address of the first firmware instruction.
- `certificate`: a certified flash partition. `flash-addr` is an offset into the chip, not a CPU address.
- `component`: `base` and `size` are 32-bit integers. Every other parameter is a string or an integer.
- `hle` on a component: nemu replaces it with a stand-in; the value says what the stand-in does.
- `synthetic-drm-key`: a setting, not a fact, `#false` if missing. `#true` lets nemu answer the firmware's request for a DRM key with a made-up one. See decision 5 in [architecture.md](../architecture.md#decisions).
- A component's tag covers all its facts. Put a fact with a different tag in a child node.

## Profiles

- [rm561.kdl](rm561.kdl): Nokia 2700 classic
