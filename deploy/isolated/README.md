# Isolated Godspeed Study for Windows x64

Open PowerShell on Windows x64 with Git and Docker Desktop in Linux container mode. Clone this fork and check out the commit you want to install.

```powershell
git clone https://github.com/BC-GB/godspeed.git
cd godspeed
powershell.exe -NoProfile -ExecutionPolicy RemoteSigned -File .\deploy\isolated\Godspeed.ps1 -Action Build
powershell.exe -NoProfile -ExecutionPolicy RemoteSigned -File .\deploy\isolated\Godspeed.ps1 -Action Start
powershell.exe -NoProfile -ExecutionPolicy RemoteSigned -File .\deploy\isolated\Godspeed.ps1 -Action StudyKey
```

Build uses the committed source and fetches pinned Linux build inputs, checksum-verified LearnHarness sources, and locked dependencies from public registries. It records the six resulting image IDs for the checked-out commit. Start uses those local IDs.

Open http://godspeed.localhost:3228/unlock and use `godspeed` and the Study key. The default start is signed out with provider access off. Import a copy of a course PDF to read it and work with citations and notes.

Run the launcher with `-Action Stop` to stop Study and retain its course and notes volumes. To update, preserve a compatible backup, check out the reviewed replacement commit, and run Build and Start again.

## Verification scope

Cloud rehearsal uses a Linux Docker engine and covers signed-out startup, PDF import and citations, notes, restart, and the spending lock. Teaching and cancellation use synthetic inference. Windows Docker Desktop on the local machine and live provider use require separate verification. Native desktop builds have their own runtime and update behavior.
