# Upstream maintenance specification

## Purpose

Keep the fork current with Godspeed and adopt applicable LearnHarness improvements while preserving Study workflows.

## Requirements

### Requirement: Review both upstreams

Each update review SHALL record the exact Godspeed and LearnHarness revisions compared with the last reviewed inputs. It SHALL record the disposition of each relevant change and review changes to executable source, workflows, dependencies, generated assets and installers before running the affected builds.

#### Scenario: LearnHarness improves a Study workflow

- **WHEN** a LearnHarness change improves an in-scope Study workflow
- **THEN** the fork SHALL adopt it if it passes compatibility and security review, and verify it through the isolated package's normal entry point

### Requirement: Verify feature preservation

Each update review SHALL compare affected workflows with the upstream feature inventory and record what was verified, what differs and what still needs coverage.

#### Scenario: An original feature depends on the desktop host

- **WHEN** an original feature needs a host capability outside the isolated package
- **THEN** the review SHALL identify that feature and limit its parity claim to the tested scope
