# Upstream maintenance specification

## Purpose

Maintain Godspeed as the active study app. Use releases from both Godspeed and LearnHarness to find improvements worth adopting in Godspeed. Standalone LearnHarness is retired.

## Requirements

### Requirement: Review both upstreams

Each update review SHALL record the exact Godspeed and LearnHarness revisions compared with the last reviewed inputs. It SHALL record the disposition of each relevant change and review changes to executable source, workflows, dependencies, generated assets and installers before running the affected builds.

#### Scenario: LearnHarness releases a new version

- **WHEN** LearnHarness publishes a release
- **THEN** the review SHALL consider relevant changes for Godspeed and keep the standalone app retired unless the owner explicitly reactivates it

#### Scenario: LearnHarness improves a Study workflow

- **WHEN** a LearnHarness change improves an in-scope Study workflow
- **THEN** the fork SHALL adopt it if it passes compatibility and security review, and verify it through the isolated package's normal entry point

### Requirement: Preserve the responsibilities of the isolated package

The release review SHALL protect the laptop, local network and ChatGPT credentials and access from foreign code. It SHALL verify the affected Study workflows, including saved course files and progress, owner-only Tailscale access, and use of the signed-in ChatGPT plan through the isolated broker.

### Requirement: Verify feature preservation

Each update review SHALL compare affected workflows with the upstream feature inventory and record what was verified, what differs and what still needs coverage.

#### Scenario: An original feature depends on the desktop host

- **WHEN** an original feature needs a host capability outside the isolated package
- **THEN** the review SHALL identify that feature and limit its parity claim to the tested scope
