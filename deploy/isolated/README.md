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

For use on this computer, start with `-Action Start -StudyAccess Local` on Docker Engine 28 or later and open http://godspeed.localhost:3228 directly. The launcher saves that choice in the local checkout. Use `-Action Start -StudyAccess Key` to require the Study key again. Use key access for proxies other than the Tailscale configuration below.

For access from your own Tailscale devices, add `-TailnetPort 10000` to your usual Local start command and run `tailscale serve --bg --https=10000 http://127.0.0.1:3228`. Use an unused Tailscale HTTPS port and the same number in both commands. The launcher saves the HTTPS address and pins the current Tailscale account. Devices signed in to that account can study without a separate Godspeed login. ChatGPT sign-in stays on the laptop. To turn off this access, run `tailscale serve --https=10000 off` and use `-TailnetPort 0` when starting Godspeed.

When started with `-AccountSetup` and the verified provider addresses, open **Settings → Teacher** in local Study. **Connect ChatGPT** opens OpenAI in the current tab and returns to Teacher after sign-in. Teacher shows the connection and whether the tutor is enabled. The isolated broker stores the credentials and requires ChatGPT plan permission. Local Study follows the usage limits and credit preferences set in ChatGPT. Key access uses the local plan-only approval record.

Run the launcher with `-Action Stop` to stop Study and retain its course and notes volumes. To update, preserve a compatible backup, check out the reviewed replacement commit, and run Build and Start again.

## Verification scope

Cloud rehearsal uses a Linux Docker engine and covers signed-out startup, PDF import and citations, notes, restart, and the spending lock. Teaching and cancellation use synthetic inference. Windows Docker Desktop on the local machine and live provider use require separate verification. Native desktop builds have their own runtime and update behavior.
