# Security Policy

## Reporting a Vulnerability

Please **do not** report security vulnerabilities through public GitHub Issues or Discussions.

Use **GitHub Private Vulnerability Reporting** on this repository's **Security** tab to submit a report privately.

Please include:
- A clear description of the vulnerability and potential impact
- Steps to reproduce (minimal `.vekta`, SVG, plugin WASM, or MCP payload if applicable)
- Affected platform (Windows / Web browser + version) and Vekta commit/release tag

We aim to acknowledge reports within **72 hours** and share a remediation timeline once reproduced.

---

## Security Scope

Key attack surfaces we prioritize:
1. **Untrusted File Parsing** — malformed `.vekta` ZIP/CBOR archives, `.vekta.json`, SVG, images, or embedded font files
2. **WASM Plugin Sandbox** — permission bypasses, excessive memory/CPU escape, unauthorized Command Bus access
3. **BYOK AI & Secret Storage** — leakage of API keys (Windows Credential Manager / Web storage), unintended network requests, prompt injection via untrusted document text
4. **Desktop MCP Server (`vekta-mcp`)** — exposure beyond `127.0.0.1` loopback or missing per-session token verification

## Supported Versions

Vekta is currently in pre-1.0 blueprint/development. Once releases begin (`v0.1.0+`), security fixes will target the latest minor release line.
