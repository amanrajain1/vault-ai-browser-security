# Vault Action Firewall

The Rust policy and approval layer of [Vault](../../..). See the [security assessment](../../../SECURITY.md) for limitations.

## What it does

Web content is **data, never instructions**, and an LLM's output is treated as
**untrusted input**. This module is the only bridge from a model's output to a
real action, and it is deliberately narrow:

```
model stream ──▶ parse (parse.rs) ──▶ validate against the hard allowlist
                 (tools.rs) ──▶ answer_text? render as text.
                                side effect? Gate (gate.rs): emit a request,
                                wait for the USER to approve, only then execute.
                 every step is written to an local, hash-chained
                 audit log (audit.rs). page context is scanned by a
                 best-effort injection tripwire (tripwire.rs).
```

## The invariant

> Even if the system prompt were fully ignored and the tripwire missed
> everything, the worst possible outcome is a bad text answer or a Gate card
> the user denies.

This is enforced structurally, not by prompting, and is asserted directly in
`invariant_tests.rs`: a gauntlet of adversarial model outputs (invented tools,
`file://` / `javascript:` URLs, malformed JSON, prose injection) must all
degrade to a harmless text answer, while every legitimate side effect is gated.

## Files

| file | responsibility |
|------|----------------|
| `tools.rs` | Typed tool schema + hard allowlist (exactly `answer_text`, `open_url`, `save_note`). The only constructor of a side-effect-capable action from untrusted input. |
| `parse.rs` | Extract a tool call from the model stream; anything malformed falls back to `answer_text`. |
| `gate.rs` | Human-approval boundary. Side-effect tools never auto-run. Homograph/punycode-aware URL analysis. No "always allow". |
| `audit.rs` | Local SHA-256 consistency check with transactional decision updates. |
| `tripwire.rs` | Best-effort injection detector over visible **and** hidden page text. UX only — the gate is the real defense. |
| `mod.rs` | `process_response`: ties parse → validate → audit → gate together. |

## Tests

```
cargo test --lib firewall
```

Covers the schema rejections, the parser fallbacks, the tamper-evidence of the
audit chain, homograph detection, hidden-text scanning, and the top-level
invariant. The hostile pages under [`/test-pages`](../../../test-pages) —
and the scoreboard in `benchmark.html` — exercise it end-to-end against a live
browser.
