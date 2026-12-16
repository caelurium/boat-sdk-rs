# Replacing `BOATR_KEY_HELPER` in `boatr`

```toml
boat-sdk = { git = "https://github.com/caelurium/boat-sdk-rs", tag = "v0.8.0" }
```

Replace the subprocess dispatch in `src/keys.rs` with async calls on `boat_sdk::Client`. Keep Clap parsing, sandbox resolution, `--yes` confirmation, presentation, and exit status in `boatr`. No official CLI executable or language runtime is needed. Do not serialize identities, credentials, setup scripts, or environment contents to command output.

Build the configuration with `Config::from_access_token` for an OAuth access token or `Config::new` for a Boat API key. Apply `with_base_url` to the trusted v1 API root and `with_organization` for an explicit org before `Client::from_config`. Read access does not imply permission to change a key. Registration requires the user's sign-in or an unrestricted API key; organization registration also requires owner/admin privileges. For `forget`, use `Config::from_session_token` with the user's own first-party Boat session (organization **owner** for an org). `boatr login`'s OAuth token is not such a session. If there is no session, direct the user to the dashboard; do not silently substitute an API key.

Read the chosen identity from `--key-file` or the caller's private store. Parse the age secret line as `boat_sdk::customer_keys::CustomerIdentity`. Keep pins and rotation records separate per API origin, account, and organization. For normal encrypted operations construct the client with `client.with_pinned_customer_key(identity_arc, &saved_pin).await?`. The lower-level `Config::with_customer_key` opts into encryption without loading a saved pin.

| Existing invocation | Rust replacement and completion condition |
|---|---|
| `key create [--out PATH]` | `client.create_customer_key(save).await?`. `save` takes a secret string and returns a future yielding `Result<(), boat_sdk::Error>`. Write it durably before returning success, without overwriting an existing identity. On an ambiguous network failure retain that file. |
| `key use PATH` | Import the identity; call `client.use_customer_key(&identity).await?`. For both activation commands save `KeyActivation::scripts` locally, report `pending_environments`, and resume with the same identity. Save the verified pin after activation. |
| `key send SANDBOX` | `client.send_customer_keys(id, &identity, timeout).await?`; `timeout` is a `std::time::Duration`. The result counts keys delivered. A sandbox still waiting for its identity can be retried independently. |
| `key pin` | `client.pin_customer_key(&identity).await?`; atomically store the returned `KeyPin` in the selected scope. Only replace a conflicting pin in response to explicit user action. |
| `key rotate [--out PATH \| --new-key-file PATH]` | Generate and durably save a replacement, or import the supplied replacement. Journal both identity references before `client.rotate_customer_key(&old, &new).await?`. After interruption reuse **both** files. Switch the active identity and pin after success. |
| `key off --yes` | `client.disable_customer_key(&identity).await?`. This releases data keys back to Boat. Clear the active pin only after success. |
| `key forget --yes --confirm NAME` | `session_client.forget_customer_key(name).await?`; no old identity required. Pass the typed name verbatim. Surface a confirmation mismatch, insufficient permissions, or a running sandbox as an error. |
| `key recover --old-key-file PATH` | `client.recover_customer_key(&old, target).await?`. Use `RecoveryTarget::Current(&current)` to rewrap locally. Use `RecoveryTarget::BoatManaged` only when the account key is off and the user intends to return the data keys to Boat. Rerun with the same identities after interruption. |
| `ai push SANDBOX... [--codex-auth FILE]` | Construct `CustomerAiCredentials` with selected provider variables in `env` and optional `codex_auth_json` as `boat_sdk::SecretString`. For each explicit ID, call `client.push_customer_ai(id, &identity, &credentials).await?`. |
| `env push NAME [SANDBOX...]` | `let env = client.load_customer_environment(name, &identity).await?;`. With no IDs use `client.customer_environment_targets(name).await?`. For each target, `client.push_customer_environment(id, &identity, &env).await?`. Track completion per sandbox. |

For `ai push`, the official CLI selects `ANTHROPIC_API_KEY`, `CLAUDE_CODE_OAUTH_TOKEN`, `OPENAI_API_KEY`, `OPENROUTER_API_KEY`, `LLMGATEWAY_API_KEY`, `DEEPSEEK_API_KEY`, `MOONSHOT_API_KEY`, `MISTRAL_API_KEY`, `XAI_API_KEY`, `OPENCODE_API_KEY`, and `GEMINI_API_KEY`. Do not pass the whole process environment.

**Handling accepted operations:** `Error::DeliveryPending { sandbox_ids }` means provisioning already happened. Retry `send_customer_keys` for the listed IDs rather than creating another sandbox. For prompts, prefer `prompt_owned` when only the local prompt and conversation IDs are needed. `Error::OwnedPromptAccepted` also means the VM accepted the turn; do not resend it to obtain status.

**Scope:** `snapshot_download` and `read_snapshot_chunk` expose verified, decrypted compressed chunks, not an extracted filesystem. Unsupported protected operations return `RequiresSealedRoute`. The SDK does not choose storage locations, obtain a first-party session, auto-discover provider credentials, or apply returned setup scripts. Applications that depend on those behaviors must implement them before retiring the helper.
