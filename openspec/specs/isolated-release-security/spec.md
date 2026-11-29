# Isolated release security specification

## Purpose

Protect course data, credentials and the local system when preparing and updating isolated Study.

## Requirements

### Requirement: Approve an exact package before local replacement

An isolated package SHALL record its commit, source tree, build inputs, image identities, package checksum and verification results. The launcher SHALL require a deliberate local replacement and SHALL exclude automatic software updates.

#### Scenario: Upstream publishes a release

- **WHEN** an upstream release or fork build appears
- **THEN** the installed package SHALL continue using its approved inputs until the owner installs a verified replacement

#### Scenario: The owner builds from a clean checkout

- **WHEN** the owner explicitly builds a reviewed fork commit
- **THEN** the build SHALL use the committed source and pinned public inputs, and the launcher SHALL verify the resulting local image identities against that commit before starting Study

### Requirement: Isolate host data and credentials

Study SHALL start signed out with provider access disabled. Its services SHALL receive only approved environment values and role-specific storage. Study and tutor SHALL have no access to host home directories, browser profiles, the Docker socket, API keys or broker credentials. An explicitly enabled provider path SHALL use the broker, require ChatGPT plan consent and avoid API-key fallback. Local Study SHALL follow the provider's usage and credit controls. Key access SHALL require the local plan-only approval record.

#### Scenario: The host has a signed-in browser or API keys

- **WHEN** the default package starts on that host
- **THEN** Study and tutor SHALL receive neither the browser session nor the keys, and the signed-out broker SHALL refuse inference

#### Scenario: The owner enables access from their Tailscale devices

- **WHEN** the owner configures an HTTPS Tailscale address for local Study
- **THEN** the Study port SHALL stay bound to host loopback, and remote requests SHALL use the configured HTTPS origin and the owner's identity verified by Tailscale Serve
- **AND** remote Study SHALL use the existing tutor access, while account sign-in and local settings writes SHALL stay available only on the laptop

### Requirement: Enforce permissions independently of content

The release SHALL review the data accessible to each role and the destination, purpose and data categories of each outbound flow. Application permissions SHALL govern file access, tool calls and outbound requests when course files, generated text or external content contain instructions. Lesson file tools SHALL open only files within the approved working folder, its attachments and the lesson's space. The isolated tutor SHALL obtain course data through those application tools.

#### Scenario: Course material includes a request to send data

- **WHEN** imported content asks an agent to read credentials or send data outside an approved destination
- **THEN** the file, tool and network boundaries SHALL deny the unapproved action

### Requirement: Record the scope of verification

The release review SHALL verify source and packaged inputs for credential access, host mounts, privileges, outbound flows and update triggers. It SHALL record synthetic workflow checks, scanner coverage and any remaining platform or account coverage in private evidence.

#### Scenario: A source-only scanner is unavailable

- **WHEN** independent source-only validation cannot complete
- **THEN** the verification record SHALL identify the missing result and state the scope of the completed review
