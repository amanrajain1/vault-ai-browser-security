# Security assessment

## Scope and trust boundaries

This developer review covers AI chat tool requests in Vault. The untrusted inputs are webpage content, hidden page text and model output. The trusted components are the browser control webview, Rust core and local OS. The protected assets are navigation authority, note content, files, credentials and the user's decision history.

| STRIDE category | Control | Residual risk |
| --- | --- | --- |
| Spoofing | Privileged commands check the caller webview. The card displays the parsed destination host. | A user can still approve a deceptive destination. |
| Tampering | Typed requests stay in Rust. Decision changes verify the local chain inside a transaction. | An actor with local write access can replace the database or remove its tail. |
| Repudiation | Separate pending, authorized and outcome states preserve the difference between consent and success. | A crash can leave an unresolved record. No third party attests to the log. |
| Information disclosure | The note preview renders text. Audit export requires a user action and never falls back to the console. | Prompts, model responses, context references, notes and Markdown exports may contain sensitive material. Clipboard history can retain copies. |
| Denial of service | Tool fields have size limits. Live requests expire after five minutes. | Verification scans the log. Large histories and many pending requests may consume resources. |
| Elevation of privilege | The chat tool allowlist has no generic execution operation. Pending requests are consumed once. | A compromised trusted UI or operating system is outside this boundary. |

## How to interpret the audit viewer

The local SHA-256 chain checks consistency of surviving records. The viewer displays up to 300 recent entries. Copying JSON exports up to 1,000. The verifier checks the full stored chain. A mismatch can also be caused by legacy records or corruption. Preserve a private copy for investigation. Avoid publishing the database, raw log, browser profile, credentials, prompts or screenshots containing personal information.

A pending request held in memory cannot survive a restart. Historical pending rows can remain after interruption. An authorized row without a final result means the outcome is unknown. Confirm the destination before repeating the action. File writes and browser navigation cannot be rolled back by SQLite.

## Reporting

Use the repository's private vulnerability reporting channel when available. Include the revision, platform, synthetic fixture, expected decision and observed result. Keep sensitive details out of public issues. The project has no production support commitment.
