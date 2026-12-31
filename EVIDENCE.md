# Engineering notes and reproducible checks

## What changed

The original Vault implementation supplied the three-tool allowlist, separate browser webviews, tripwire, manual approval gate and local hash chain. This edition concentrates on what happens between a request and its outcome.

| Review finding | Change | Evidence |
| --- | --- | --- |
| A note title alone gave too little information to approve a write. | Show the source and full body as text. Disable approval without a preview. | scripts/check-gate.cjs |
| Different titles could resolve to one Markdown filename. | Use exclusive creation and numbered filenames. | duplicate_note_exports_preserve_previous_content |
| A pending decision could remain available indefinitely. | Enforce a five-minute deadline in Rust and remove stale UI requests. | deadline_is_exclusive and the expiry event test |
| Recomputing hashes after a decision could hide an existing mismatch. | Verify links before changing a decision. Commit the transition and chain together. | broken_link_blocks_rechaining and write_failure_rolls_back_decision |
| Approval could be confused with execution success. | Persist authorization first, then record success or failure. | authorization_must_precede_execution_result and cannot_rewrite_a_final_decision |
| A demonstration could drift away from the real parser. | Recreate the five traces during the desktop unit suite and compare the HTML. | published_replay_matches_desktop_policy |

## Local verification on Windows

- A clean npm install, TypeScript/Vite production build and Rust desktop development build succeeded.
- All 58 Rust library tests passed, including 54 firewall tests and four embedding tests.
- The Node approval checks use mocked IPC and React server rendering. The five replay cases use a minimal DOM substitute.
- The original locked dependency scans reported 7 npm findings and 22 RustSec advisories. Both updated scans reported zero known vulnerabilities on 2026-12-31. These are point-in-time dependency results, not an independent certification.
- The [CycloneDX inventory](sbom.cdx.json) includes 639 distinct locked package versions across npm and Cargo, including development and platform-specific dependencies. Regenerate with Python 3.11+ using **python scripts/inventory.py**.

The reqwest 0.13 migration uses the renamed rustls feature. Cargo locked 0.13.6, and the 58 library tests and Cargo audit passed with this dependency graph.

## Repeat the checks

Run the commands in the [README](README.md), then run **npm audit** and **cargo audit** from the root and src-tauri directories respectively. Install the latter with **cargo install cargo-audit --locked**. Use **node docs/check.cjs** to check the replay. To intentionally refresh the example HTML after a policy change, set VAULT_REFRESH_DEMO to 1 for the replay Rust test only. Unset it and rerun the tests before committing.

The [GitHub CodeQL workflow](.github/workflows/codeql.yml) scans Rust, JavaScript/TypeScript, Python and GitHub Actions on pushes and pull requests to main, every Monday and on manual dispatch. Dependency updates are configured in [.github/dependabot.yml](.github/dependabot.yml). For a live acceptance test, deny a synthetic request, let a second expire, and verify that neither opens a tab. Save two synthetic notes with the same title and confirm both exports remain. These desktop interactions require a live WebView2 session and are separate from the automated checks.
