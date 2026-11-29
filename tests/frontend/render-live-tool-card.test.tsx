/**
 * The LIVE tool-input card: what a
 * tool call looks like while the agent writes it — Braille spinner +
 * shimmered activity label in the header (the retired bottom line's
 * text, one glimmer recipe), the streaming input watchable on expand.
 * These pins hold the working-state grammar on the card.
 */
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { renderToStaticMarkup } from "react-dom/server";
import { parseHTML } from "linkedom";
import { LiveToolCard } from "../../src/frontend/components/artifacts/live-tool-card.tsx";
import { ToolCallCard } from "../../src/frontend/components/artifacts/tool-call-card.tsx";

function part(tool: string, input: unknown) {
	return { type: `tool-${tool}`, toolCallId: "c1", state: "input-streaming", input };
}

describe("LiveToolCard (the working-state grammar)", () => {
	it("spinner + shimmered activity label + headline arg, input on expand", () => {
		const html = renderToStaticMarkup(<LiveToolCard part={part("read", { path: "notes.md" }) as never} />);
		assert.match(html, /data-testid="live-tool-card"/);
		assert.match(html, /data-testid="braille-spinner"/);
		// the label names the ACTUAL tool (the old bottom line's text)
		assert.match(html, /Reading a file…/);
		// the headline argument rides the header
		assert.match(html, /notes\.md/);
		// the streaming input is shown in the expandable body
		assert.match(html, /Input \(streaming\)/);
		assert.match(html, /notes\.md/);
	});

	it("unknown tools stay generic; jobs get their dispatch labels", () => {
		assert.match(renderToStaticMarkup(<LiveToolCard part={part("mystery_tool", {}) as never} />), /Working…/);
		assert.match(
			renderToStaticMarkup(<LiveToolCard part={part("research", { query: "x" }) as never} />),
			/Dispatching research…/,
		);
	});

	it("no input yet renders a placeholder, not an empty pre", () => {
		const html = renderToStaticMarkup(<LiveToolCard part={part("grep", undefined) as never} />);
		assert.match(html, /<pre[^>]*>…<\/pre>/);
	});
});

it("keeps a long file path readable as a tool call goes from live to settled", () => {
	const path = `/Users/learner/${"course-material/".repeat(6)}${"notes-".repeat(12)}.md`;
	const live = part("read", { path });
	for (const card of [<LiveToolCard part={live} />, <ToolCallCard part={{ ...live, state: "output-available" }} />]) {
		const { document } = parseHTML(renderToStaticMarkup(card));
		const headline = document.querySelector("span[title]");
		assert.equal(headline?.getAttribute("title"), path);
		assert.equal(headline?.textContent, path);
		assert.ok(headline?.classList.contains("wrap-anywhere"));
		assert.ok(!headline?.classList.contains("truncate"));
	}
});
