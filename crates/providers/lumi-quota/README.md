# Quota sources

Lumi polls explicit sources in `quota.providers` alongside the enabled local auto-detection sources. Each entry uses the existing `provider`, `account_label`, `endpoint`, `credential` and `accent_rgb` fields. `credential` names a Windows generic credential whose target is `Lumi:<name>`. Store keys, tokens and cookies in the credential value.

| `provider` | `endpoint` | Credential value |
| --- | --- | --- |
| `claude_local` | Optional path to Claude Code usage JSON, desktop `plan-usage-history.json`, or `stats-cache.json` | None |
| `codex_local`, `gemini_local`, `antigravity_local` | Optional local usage file. Antigravity also accepts a JSON `/usage` or `/credits` report. | None |
| `antigravity_cli` | Optional absolute path to Google's signed `agy.exe` | None. Uses the current CLI login. |
| `kiro` | Optional path to `kiro-auth-token.json` | None. Uses the login in the cache. |
| `deepseek`, `kimi`, `kimi_coding`, `opencode_go` | Omit for the default service URL | API key or Kimi Code access token |
| `minimax`, `glm` | `cn` or `global` selects the region. Omitted values use each provider's existing default. | Coding Plan key |
| `codex_subscription` | Omit | Access token, or JSON with `access_token` and `account_id` |
| `gemini_web` | Omit for the default Google account, select a slot from `0` to `9` for an explicit `/u/N/` route, or enter a Google email for `authuser` | Manually supplied Gemini session Cookie header value, with or without the header name |
| `doubao` | Omit | Doubao session cookie header value |
| `grok_bot` | Omit | Grok Bot access token |
| `workbuddy` | `https://www.codebuddy.cn` by default, or `https://www.workbuddy.cn` | JSON with `uid` and `access_token` plus optional `domain`, or `uid` and `cookie` plus optional `user_agent` |
| `newapi`, `one_api`, `sub2api`, `relay_general` | HTTPS relay base URL | API key |
| `new_api_user` | HTTPS New API base URL | JSON with `access_token` and `user_id` |
| `openai_compatible`, `new_api`, `new-api`, `relay_custom` | HTTPS compatible quota endpoint or relay base URL | API key |

`relay_custom` reads the compatible JSON format. It accepts `used` and `limit`, `quota` and `used_quota`, or `balance`, plus optional `unit` and `reset_at`. Refreshes use configured credentials and read-only quota endpoints. Renew vendor sessions in the originating client or replace the stored credential when it expires.

For Gemini web subscriptions, check the account against [Gemini usage](https://gemini.google.com/usage) and add each account separately. Verification reads the five-hour and weekly windows when available. Direct save skips the online check. Lumi polls independently while the saved session remains valid. No browser extension is required. Google account slot numbers can change after signing out or reordering accounts. Recheck the selected slot before reconnecting. Never share session headers or include them in logs or screenshots.
