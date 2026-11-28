# Isolated Godspeed for Docker Desktop

The browser opens on the laptop at http://127.0.0.1:3228/unlock. Use Godspeed's own spaces, Study lessons, Graph and Path. Import copies of course files from your browser. The notes folder belongs to Godspeed's persistent course storage. Keep that storage when stopping or replacing the containers.

The approved Linux study and browser images must be present in Docker Desktop. The image IDs in Compose are immutable. The release uses the hardened Godspeed server from `815d775bb3aa36ba95f91f7bc8555fa34cf8fc51` and the verified browser bundle from `895d1deee42fcc927947cc7da2a9d539227c3e00`. The Study image includes the SIL Open Font License for Source Sans 3. Godspeed uses its own Compose project and volumes with the pinned LearnHarness tutor and broker components.

Run `Godspeed.ps1` to start on loopback with provider access disabled. Run `Godspeed.ps1 -Action StudyKey` from a private terminal to obtain the browser access key. `Godspeed.ps1 -Action Status` shows the running services. `Godspeed.ps1 -Action Stop` stops the deployment while keeping courses, notes and credentials. Start through the script so the firewalls come up before the services that depend on them.

The launcher prepares separate volumes for the tutor’s Godspeed connection key and the Study socket. Study keeps its native key in its protected data file. Existing courses and lessons use the same course volume when upgrading.

## Account and tutor activation

Activate provider access after release review and an explicit decision to enable it. Verify the current public IPv4 addresses for `auth.openai.com` and `api.openai.com`. Start with `-AccountSetup -AuthIPv4 <address> -ApiIPv4 <address>` and use `-Action OpenAccount` for sign-in. The callback returns to the laptop on a separate loopback port. Close the setup window and run `-Action CloseAccount` when finished.

The broker locks inference until the operator verifies that paid credits are disabled and obtains subscription-only consent for this account and registration. Use `-Action AccountStatus` for the current registration key. The private version 2 approval record has the fields `version` (2), `authorization` (`persistent-subscription-only`), `accountKey`, `paidCreditsDisabled` (true), `evidenceSha256` (the SHA-256 of the verified evidence), and `verifiedAt` (Unix milliseconds). Once the checks and consent are recorded, use `-Action RecordAccountApproval -AccountApprovalFile <path>`. The broker never reads an API key in this deployment.

Activate the two tutor processes with `-Model <approved-model-id>` and the verified provider addresses. Provider-address changes require fresh verification.

The course, vault and subscription volumes should be backed up and restored independently. Keep subscription backups private. To roll back, stop the deployment and use the previous reviewed package against a compatible course backup for the same project. Both browser endpoints bind to Windows loopback by default.
