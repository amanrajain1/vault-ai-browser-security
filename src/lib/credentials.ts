import { invoke } from "@tauri-apps/api/core";

/* Password vault client. The frontend only ever sees origin + username — never
 * the secret. Adding sends the password once to the trusted core (like the
 * cloud API-key flow); copying happens entirely in Rust (clipboard), so the
 * plaintext never comes back here. No page autofill, never AI-reachable. */

export interface Credential {
  id: number;
  origin: string;
  username: string;
  created_at: number;
}

export const listCredentials = () =>
  invoke<Credential[]>("list_credentials");

export const addCredential = (origin: string, username: string, secret: string) =>
  invoke<number>("add_credential", { origin, username, secret });

export const deleteCredential = (id: number) =>
  invoke("delete_credential", { id });

/** Copies the password to the clipboard in the Rust core; nothing is returned. */
export const copyCredential = (id: number) =>
  invoke("copy_credential", { id });
