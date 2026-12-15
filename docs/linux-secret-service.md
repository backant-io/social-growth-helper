# Secret storage (local app data)

Social Growth Helper stores API keys and OAuth tokens in the **local app data directory**:

- macOS: `~/Library/Application Support/social-growth-helper/secrets.json`
- Linux: `~/.local/share/social-growth-helper/secrets.json`

That file lives outside the `.app` / install tree, so ad-hoc Mac rebuilds and package updates do not trigger Keychain ACL or passphrase prompts. Settings → Security reports the backend as **local app data**.

## Migration from Keychain / Secret Service

Older builds wrote secrets to macOS Keychain or Linux Secret Service (libsecret). On first read of a key that exists only in that legacy store, the app copies it into `secrets.json` and prefers the file thereafter. If the legacy store is missing, locked, or ACL-denied, the read returns “no key” instead of failing — re-save the key in Settings → AI models.

New writes never go to Keychain / libsecret.

## Linux packaging note

Linux packages no longer depend on `libsecret` / gnome-keyring. The `keyring` crate remains linked only so a one-time migrate from an existing Secret Service entry can succeed when a daemon happens to be available. Normal Scout, draft, and scoring never require it.

## Historical Secret Service setup

If you still need to unlock a legacy entry to migrate it once, any freedesktop Secret Service provider works (GNOME Keyring, KeePassXC, KDE Wallet). After migrate, you can ignore it.
