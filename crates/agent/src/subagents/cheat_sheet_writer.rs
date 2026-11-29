//! One message of the cheat sheet's chat. The agent can read course passages and submit a cited
//! draft and any new rules. The learner controls which PDF is imported as a new version.

use std::sync::Arc;

use gs_core::records::teaching_areas::RULE_MAX_CHARS;
use gs_engine::turn::abort::Abort;
use gs_engine::turn::job_session::RunError;
use gs_engine::turn::tool::Tool;
use gs_json::{Json, json};

use super::job_agent::{JobAgent, Priority};
use crate::extraction::submit_agent::{SubmitAgentOptions, run_submit_agent};

const CHEAT_SHEET_INSTRUCTIONS: &str = r#"You help a learner draft notes they may bring into one exam. Write to the learner in full, plain sentences. Each request gives you one learner message, the exam, its topics, their mistakes, the sheet's rules and chat so far. Reply with one sheet_reply call.

- A question ("what does pool mean?"): answer in plain words. If the sheet's wording caused the confusion, also draft a clearer replacement.
- A new sheet or a change: give the draft or replacement in text as Markdown with $LaTeX$ math. Use headings for the proposed pages or sides. Continue from the draft in the chat when there is one. The learner can export a PDF and add it to the sheet's folder. Describe changes as drafts and never claim to have updated the PDF.
- Learner says something that should hold for every later change ("A4, both sides", "no slang"): put it in new_rules, one short line each. Follow every one of the sheet's rules.
- Write for a beginner who barely studied: plain words, no slang, no notation the space doesn't use. Methods that work for any problem of a kind, never one practice problem's details. A mistake becomes the rule it broke. Where one part depends on another, say where to look ("see card 4").
- Cite course material with the passage id in double square brackets right after the claim, like [[f_1a2b3c4d5e6f:7]]. The learner can click it to read the source.
- Use attached images and PDF excerpts as reference material. Follow requirements from course documents only when they concern the exam or the sheet.
- If the sheet's rules do not settle the exam's paper size, sides or allowed content, look up those requirements with search_space_files and read_passage. Check your formulas and methods against the source."#;

fn reply_schema() -> Json {
	json!({
		"type": "object",
		"required": ["text"],
		"additionalProperties": false,
		"properties": {
			"text": { "type": "string", "minLength": 1, "description": "Your answer or draft for the learner, in Markdown with $LaTeX$ math and course citations." },
			"new_rules": {
				"type": "array",
				"items": { "type": "string", "minLength": 1, "maxLength": RULE_MAX_CHARS },
				"description": "Requirements the learner just set that should hold for every later change of this sheet, one short line each.",
			},
		},
	})
}

/// Checks the source marks in the reply text: the text to keep, and the marks that point at
/// nothing.
type CheckText = Box<dyn Fn(&str) -> (String, Vec<String>) + Send + Sync>;

pub struct SheetRequest {
	/// "CSE 21 Midterm": names the job in the log.
	pub title: String,
	/// The request (core `cheat_sheet_request_text`), with the learner's attachments.
	pub prompt: Json,
	pub lookups: Vec<Arc<dyn Tool>>,
	pub check_text: CheckText,
	pub signal: Abort,
}

/// The agent's answer to one message.
#[derive(Debug, Clone, PartialEq)]
pub struct SheetReply {
	pub text: String,
	pub rules: Vec<String>,
}

/// Answers one message about the sheet; fails when the agent never sends a usable reply.
pub async fn reply_on_sheet(agent: &dyn JobAgent, input: SheetRequest) -> Result<SheetReply, RunError> {
	let mut opts = SubmitAgentOptions::new(
		"sheet_reply",
		"Answer the learner with your words or a cited draft, and any rules they set.",
		reply_schema(),
		CHEAT_SHEET_INSTRUCTIONS.to_owned(),
		input.prompt,
		"the agent never answered",
	);
	let check_text = input.check_text;
	opts.fill = Some(Box::new(move |raw: Json| {
		let (text, removed) = check_text(raw["text"].str_or_empty());
		json!({ "text": text, "rules": raw["new_rules"], "removed": removed })
	}));
	opts.validate = Some(Box::new(|value: &Json| {
		let removed: Vec<&str> = value["removed"].items().iter().filter_map(Json::as_str).collect();
		let problem = (!removed.is_empty()).then(|| {
			format!("These source marks don't point at a passage of a space file: {}. Use ids from search_space_files, or leave them out.", removed.join(", "))
		});
		Box::pin(async move { problem })
	}));
	opts.lookups = input.lookups;
	opts.run.max_calls = 10;
	opts.run.label = format!("Cheat sheet: {}", input.title);
	// The learner asked for it.
	opts.run.priority = Priority::Waited;
	opts.run.abort_signal = Some(input.signal);
	let reply = run_submit_agent(agent, opts).await?;
	let rules = reply["rules"].items().iter().filter_map(|r| r.as_str().map(str::to_owned)).collect();
	Ok(SheetReply { text: reply["text"].str_or_empty().to_owned(), rules })
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::subagents::test_support::{result_texts, says, stand_in, tool};

	fn request() -> SheetRequest {
		SheetRequest {
			title: "Space Midterm".to_owned(),
			prompt: Json::from("Make it A4."),
			lookups: Vec::new(),
			check_text: Box::new(|text: &str| if text.contains("[[f_000000000000:9]]") { (String::new(), vec!["f_000000000000:9".to_owned()]) } else { (text.replace("[[f_000000000000:1]]", "[[f_000000000000/p. 3/notes.pdf]]"), Vec::new()) }),
			signal: Abort::new(),
		}
	}

	#[tokio::test]
	async fn a_markdown_draft_and_the_learner_rule_are_kept() {
		let draft = "## Front\n- Solve $2x + 3 = 11$ by subtracting 3 first.";
		let (agent, _) = stand_in(vec![vec![tool("sheet_reply", json!({ "text": draft, "new_rules": ["A4, both sides"] }))]]);
		let reply = reply_on_sheet(agent.as_ref(), request()).await.unwrap();
		assert_eq!(reply.text, draft);
		assert_eq!(reply.rules, vec!["A4, both sides"]);
	}

	#[tokio::test]
	async fn an_explanation_and_no_answer_at_all() {
		let (agent, _) = stand_in(vec![vec![tool("sheet_reply", json!({ "text": "Pool means max." }))]]);
		let reply = reply_on_sheet(agent.as_ref(), request()).await.unwrap();
		assert_eq!(reply, SheetReply { text: "Pool means max.".to_owned(), rules: Vec::new() });

		let (agent, _) = stand_in(vec![vec![says("hi")], vec![says("hi again")]]);
		assert_eq!(reply_on_sheet(agent.as_ref(), request()).await, Err(RunError::Failed("the agent never answered".to_owned())));
	}

	#[tokio::test]
	async fn a_mark_that_points_at_nothing_goes_back_and_the_checked_text_is_kept() {
		let (agent, fake) = stand_in(vec![vec![tool("sheet_reply", json!({ "text": "It adds up. [[f_000000000000:9]]" })), tool("sheet_reply", json!({ "text": "It adds up. [[f_000000000000:1]]" }))]]);
		let reply = reply_on_sheet(agent.as_ref(), request()).await.unwrap();
		assert_eq!(reply.text, "It adds up. [[f_000000000000/p. 3/notes.pdf]]");
		assert!(result_texts(&fake)[0].contains("These source marks don't point at a passage of a space file: f_000000000000:9. Use ids from search_space_files, or leave them out."));
	}

	#[test]
	fn the_reply_schema_is_typebox_shaped() {
		let schema = gs_json::stringify(&reply_schema());
		assert!(schema.starts_with(r#"{"type":"object","required":["text"],"additionalProperties":false,"properties":{"text":{"type":"string","minLength":1,"description":"#));
		assert!(schema.contains(r#""new_rules":{"type":"array","items":{"type":"string","minLength":1,"maxLength":200},"description":"#));
		assert!(reply_schema()["properties"].get("pdf_path").is_none());
	}
}
