# Isolated Godspeed Study for Windows x64

Use the reviewed Windows ZIP and the README bundled inside it. The ZIP supplies the Linux images, their identities, file checksums, and the matching launcher. The archived package is the installation entry point.

## First start

1. Use Docker Desktop in Linux container mode. Verify the ZIP against the SHA-256 from the handoff, extract it, and follow the bundled README to verify the files and load the images.
2. In PowerShell in the extracted folder, run `.\Godspeed.ps1`, then `.\Godspeed.ps1 -Action StudyKey`.
3. Open http://godspeed.localhost:3228/unlock. Sign in as `godspeed` with the Study key. Import a copy of a course PDF and open Study to use citations and notes.

The default start is signed out and keeps provider access off. Use `.\Godspeed.ps1 -Action Stop` to stop the deployment and retain the course and notes volumes. Replacement is manual. Verify a reviewed replacement and preserve a compatible backup before changing a deployment that holds course data.

## Verification scope

The package was rehearsed in Cloud with a Linux Docker engine. The checks covered signed-out startup, PDF import and citations, notes, restart, and the spending lock. Teaching and cancellation used synthetic inference. Windows Docker Desktop on the laptop and live provider use require separate verification. The prepared package is a browser deployment. Upstream desktop installers have their own runtime and update behavior.
