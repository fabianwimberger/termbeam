# Security policy

## Supported versions

Security fixes go to the latest release on `main`. Before the first release,
use the current `main` branch.

## Reporting a vulnerability

Do not open a public issue for a vulnerability.

Use GitHub's private vulnerability reporting:
<https://github.com/fabianwimberger/termbeam/security/advisories/new>

If that is unavailable, email <fabian.wimberger@proton.me> with a description
of the issue, steps to reproduce, the affected version or commit and any
suggested fix. Put `termbeam security` in the subject line.

I will acknowledge the report within a few days and coordinate a fix and a
disclosure date with you. Please give me time to release a fix before writing
publicly about the issue.

## Scope

The threat model and the limits of the encryption are documented in
[docs/security.md](docs/security.md). Reports about recovering a payload
without the passphrase, frame parsing, the browser receiver, the Debian
package and the sender's read-only behavior are in scope. Issues that need a
weak or shared passphrase, a compromised endpoint or root access are known
limitations.

## Good-faith research

I will not pursue legal action against security research that stays within
your own systems, avoids privacy violations and data destruction, and gives me
a reasonable chance to fix the issue before disclosure.
