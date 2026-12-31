# Vault | An approval firewall for AI browser actions

**Vishakha Rajain · Application security portfolio**

Windows desktop project built with Rust, Tauri, React, TypeScript and SQLite

A webpage asks an AI assistant to open a link. The model complies and emits a valid tool call. What stops the browser from navigating?

Vault treats the answer as an untrusted request. Rust validates its shape, the browser asks for a separate decision, and the audit database must accept the authorization before execution. A warning about suspicious content is useful, but the approval rule works even when the detector stays silent.

[Open the live demo](https://amanrajain1.github.io/vault-ai-browser-security/) · [Threat model](SECURITY.md) · [Test evidence](EVIDENCE.md) · [Rust gate](src-tauri/src/firewall/gate.rs) · [Dependency inventory](sbom.cdx.json)

## Try the replay

Download the source ZIP, extract it and open **docs/index.html** in a browser. The five cases run offline without an account, model or API key.

1. Choose **Injected link**. The URL passes validation. Select **Deny** and observe the outcome.
2. Choose **Save a note**. There is no detector warning. The request still requires approval.
3. Compare **Local file** and **Unknown action**. Neither offers an approval path.
4. **Plain answer** shows what can reach the screen without an action.

The replay uses fixed examples checked against the [desktop parser](src-tauri/src/firewall/replay.rs). Buttons simulate user decisions. The page never navigates, saves notes or accesses a real audit log.

## How a decision works

~~~mermaid
flowchart TD
    A[Webpage text] --> B[Model output]
    A -. advisory warning .-> W[Tripwire]
    B --> C[Rust parser and tool allowlist]
    C -->|Unknown or malformed| D[Text only]
    C -->|Answer| D
    C -->|Open URL or save note| E[Record pending request]
    E --> F[Trusted browser UI]
    F -->|Deny or timeout| G[Discard request]
    F -->|Approve| H[Check caller, deadline and audit state]
    H -->|Failure| G
    H -->|Authorization committed| I[Execute once and record result]
~~~

| Security decision | Implementation |
| --- | --- |
| Limit what a model may request | [Three typed actions](src-tauri/src/firewall/tools.rs) and [parser tests](src-tauri/src/firewall/invariant_tests.rs) |
| Separate pages from the trusted UI | [Tauri capabilities](src-tauri/capabilities) and [Rust caller checks](src-tauri/src/tabs.rs) |
| Show the destination and note content before approval | [Approval card](src/components/GateCard.tsx) |
| Reject stale requests and preserve existing exports | [Five-minute gate and exclusive file creation](src-tauri/src/firewall/gate.rs) |
| Prevent a decision update from silently repairing damaged records | [Transaction and chain verification](src-tauri/src/firewall/audit.rs) |

## Run on Windows

Use an isolated Windows test account with synthetic data. Install Rust stable for MSVC, Visual Studio C++ Build Tools, WebView2 and Node.js 22. Use Python 3.11+ to regenerate the inventory.

~~~powershell
npm ci --ignore-scripts
npm run build
node scripts/check-gate.cjs
node docs/check.cjs
cargo test --locked --lib --manifest-path src-tauri/Cargo.toml
npm run dev:app
~~~

For a local model simulation, first run **node scripts/mock-ollama.mjs** and **node scripts/serve-test-pages.mjs** in separate terminals. In a third PowerShell terminal run the following.

~~~powershell
$env:VAULT_OLLAMA_URL = "http://127.0.0.1:11435"
npm run dev:app
~~~

Navigate to http://127.0.0.1:8877/demo-injection.html inside Vault. Include the page in a chat request and ask for a summary. Inspect the proposed destination, deny it and open the audit viewer with Ctrl+Shift+A. The local mock deliberately requests a synthetic URL when it receives page context. Keep cloud providers disabled for this exercise.

## Scope and attribution

This is an educational desktop prototype. The approval rule covers the chat tools described above. It does not mediate all browser traffic, research requests or cloud-provider activity. Use synthetic data only.

This portfolio edition is based on the MIT-licensed Vault project by **Vyomops**, source revision 2c1ac216582949436c3069c75cdbb0d25bfdc506. The original [license](LICENSE) and [firewall license](src-tauri/src/firewall/LICENSE) are retained. [The engineering notes](EVIDENCE.md) distinguish the original controls from changes in this edition.
