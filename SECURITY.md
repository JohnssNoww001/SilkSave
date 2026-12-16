# Security Policy

## Supported Versions

| Version | Supported |
| :--- | :--- |
| 1.1.x | ✅ Yes |
| < 1.1.0 | ❌ Please upgrade |

## Cryptographic Design (Encrypted Vault)

Silk Save's local vault uses:
- **Key Derivation:** Argon2id (PIN-wrapped master key) + recovery key support
- **Encryption:** ChaCha20-Poly1305 AEAD with per-chunk authentication
- **Brute-Force Protection:** Progressive lockout on failed PIN attempts + configurable idle auto-lock
- **Secure Shredding:** Multi-pass overwrite before file deletion (with retry on transient Windows file locks)

## Reporting a Vulnerability

If you discover a security vulnerability, please **do not** open a public GitHub issue.
Instead, report it privately via GitHub Security Advisories on this repository, including:
- Affected component (`rust/core`, `desktop`, `android`, `browser-extension`)
- Steps to reproduce or proof of concept
- Potential impact
