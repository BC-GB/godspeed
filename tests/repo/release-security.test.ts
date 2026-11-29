import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { it } from "node:test";

type Step = {
	id?: string;
	if?: string;
	uses?: string;
	run?: string;
	with?: Record<string, string | boolean>;
	env?: Record<string, string>;
};

type Job = {
	if?: string;
	needs?: string | string[];
	environment?: string;
	permissions?: Record<string, string>;
	steps: Step[];
	strategy?: { matrix: { include: { container?: string }[] } };
};

type Workflow = { on: Record<string, unknown>; jobs: Record<string, Job> };

const { load } = createRequire(import.meta.url)("js-yaml") as { load(source: string): unknown };
const workflow = load(readFileSync(new URL("../../.github/workflows/release.yml", import.meta.url), "utf8")) as Workflow;
const { source, package: packaging, draft, upload, verify, feeds, checks } = workflow.jobs;
const jobs = Object.values(workflow.jobs);
const steps = jobs.flatMap((job) => job.steps);
const realRelease = "needs.source.outputs.tag != ''";

it("resolves the tag only on main and keeps the fork out of the release jobs", () => {
	assert.deepEqual(Object.keys(workflow.on).sort(), ["schedule", "workflow_dispatch"]);
	assert.equal(source!.if, "github.repository != 'BC-GB/godspeed'");
	const resolve = source!.steps.find((step) => step.id === "ref")?.run ?? "";
	assert.match(resolve, /if \[\[ "\$GITHUB_EVENT_NAME" != workflow_dispatch \|\| "\$GITHUB_REF" != refs\/heads\/main \]\]/);
	assert.match(resolve, /git rev-parse --verify "\$tag_object\^\{commit\}"/);
	assert.match(resolve, /if \[\[ "\$commit" != "\$GITHUB_SHA" \]\]/);
	for (const [name, job] of Object.entries(workflow.jobs)) {
		for (const checkout of job.steps.filter((step) => step.uses?.startsWith("actions/checkout@"))) {
			assert.equal(checkout.with?.ref, name === "source" ? "${{ github.sha }}" : "${{ needs.source.outputs.commit }}", name);
			assert.equal(checkout.with?.["persist-credentials"], false, name);
		}
	}
});

it("keeps signing secrets and release writes behind the release gates", () => {
	assert.deepEqual(packaging!.needs, ["source", "quality", "checks"]);
	assert.deepEqual(draft!.needs, packaging!.needs);
	assert.deepEqual(feeds!.needs, ["source", "package"]);
	assert.deepEqual(upload!.needs, ["source", "draft", "feeds"]);
	assert.deepEqual(verify!.needs, ["source", "upload"]);
	assert.deepEqual(jobs.filter((job) => job.permissions?.contents === "write"), [draft, upload, verify]);
	for (const releaseJob of [draft!, upload!, verify!]) assert.equal(releaseJob.if, realRelease);
	assert.equal(packaging!.environment, "${{ needs.source.outputs.tag != '' && 'desktop-release' || 'desktop-rehearsal' }}");
	assert.equal(packaging!.permissions?.contents, undefined);
	const secretSteps = (job: Job) => job.steps.filter((step) => Object.values(step.env ?? {}).some((value) => value.includes("secrets.")));
	assert.deepEqual(jobs.filter((job) => secretSteps(job).length > 0), [packaging]);
	assert.deepEqual(secretSteps(packaging!).map((step) => step.if), [
		realRelease,
		`${realRelease} && runner.os == 'macOS'`,
		`${realRelease} && runner.os != 'macOS'`,
	]);
});

it("uses immutable actions and verifies the Linux Rust launcher before executing it", () => {
	const actionPin = /^[\w./-]+@[a-f\d]{40}$/;
	assert.doesNotMatch("actions/checkout@v7", actionPin);
	const actions = steps.flatMap((step) => step.uses ? [step.uses] : []);
	assert.ok(actions.length > 0);
	for (const action of actions) assert.match(action, actionPin);
	for (const job of [packaging!, checks!]) {
		const linux = job.strategy!.matrix.include.find((entry) => entry.container)?.container ?? "";
		assert.match(linux, /^ubuntu:22\.04@sha256:[a-f\d]{64}$/);
		const setup = job.steps.find((step) => step.run?.includes("/rustup/archive/"))?.run ?? "";
		assert.match(setup, /\/rustup\/archive\/\d+\.\d+\.\d+\/x86_64-unknown-linux-gnu\/rustup-init/);
		assert.match(setup, /[a-f\d]{64} "\$installer" \| sha256sum --check --strict[\s\S]*"\$installer" -y/);
	}
	assert.doesNotMatch(steps.map((step) => step.run).join("\n"), /https:\/\/sh\.rustup\.rs|githubcli-archive-keyring/);
});

it("compiles signed packages without restoring Rust build outputs", () => {
	const cache = packaging!.steps.find((step) => step.uses?.startsWith("Swatinem/rust-cache@"));
	assert.ok(cache?.if?.startsWith("needs.source.outputs.tag == '' &&"));
	assert.ok(packaging!.steps.some((step) => step.run?.includes("cargo fetch --locked")));
});
