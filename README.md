<p align="center">
  <img src="docs/assets/banner.png" alt="godspeed, in alpha" width="640">
</p>

## Start with isolated Study

This fork’s verified package runs Godspeed Study in a browser on Windows x64 with Docker Desktop’s Linux engine. It starts signed out with provider access off. Use the approved ZIP and its bundled instructions for PDF import, citations, and notes. [Isolated Study installation](deploy/isolated/README.md)

## Upstream Godspeed

The screenshots and feature descriptions below show the upstream desktop app. [Official Godspeed project](https://github.com/bayshores/godspeed)

<p align="center">
  <img src="docs/assets/lesson.gif" alt="An upstream Godspeed lesson with a deadline, a cited lecture page, and a practice question" width="1000">
</p>

<p align="center"><sub>Recorded with a scripted teacher on a sample course.</sub></p>

## What a lesson looks like

The GIF up top is one topic of a lesson, and it goes like this.

1. Home shows what's due, and you pick a deadline and hit Continue.
2. While the teacher gets ready you can watch its plan and the page of your lecture it's reading.
3. It explains a step at a time, quotes your own lecture and draws a plot when one helps.
4. You guess before you're told and say how sure you are, and the plot shows you what really happens.
5. Then it checks that you got it with a question you have to answer on your own.
6. Every topic ends at a stopping point, so you can quit there and pick it back up from Home.

After a right answer the teacher can give you one sentence to keep, and it shows up again later. Questions from older lessons come back when they're due too, and godspeed asks and grades those itself without calling your agent.

## Why I made it

I was using Claude to study for discrete math and it kept going in circles. I'd get stuck on a counting problem, work through it with Claude, and then ten days later I'd get stuck on basically the same problem in a new chat that had no idea we'd already done this. I even wrote a tutoring skill so it would give me hints instead of answers, but that didn't really help because every new chat still knew nothing about me.

So godspeed keeps all of that outside the chat. It saves your lessons, your answers, how sure you were on each one and a graph of what you know, and the agent you already use (Claude Code or Codex) teaches from that.

## Where it came from

godspeed is a fork of [LearnHarness](https://github.com/amosblomqvist/learnharness) by Amos Blomqvist, and the way it teaches comes from there. Working out where your understanding stops, building up from that one step at a time and saving what you learn as a graph were all in LearnHarness before I touched anything.

I forked it in late October because I couldn't hook it up to the Claude plan I was already paying for, and I didn't want to buy API credits on top of that. So the first thing I changed was who does the teaching. godspeed has no model built in, and it runs the agent you already use on your own plan to teach you.

After that I kept changing it to fit how I actually study, and about 1,500 commits later it's pretty much its own app. Spaces, files, deadlines, homework, mocks, cheat sheets, paths, plugins, the calculator and the look all got added here.

### The Rust rewrite

LearnHarness is an Electron app with a Next.js server, and godspeed was too until version 0.6.1. That's when I moved everything under the screens to Rust and swapped Electron for Tauri, and the React screens stayed the same.

| | Before | After |
| --- | --- | --- |
| Mac download | 202 MB | 49 MB |
| Windows download | 210 MB | 40 MB |
| Linux AppImage | 429 MB | 127 MB |
| Server memory when idle | 71 MB | about 10 MB |

It isn't noticeably faster to use, it's just a lot smaller and lighter on your computer.

## What's in it

| Part | What it does |
| --- | --- |
| Spaces | One for each thing you study, like a course, a certification or a language. Each has its own lessons, files, graph, deadlines and cheat sheets. |
| Files | PDFs, Word and PowerPoint files, EPUB books, notes, code, transcripts and lecture recordings. Or link a folder, Google Drive works too. |
| Deadlines | Exams, homework, quizzes, projects and interviews. Home shows the next one big, with a button to start studying for it, and the week ahead as seven day columns with a Later column after them. |
| Paths | No syllabus? Tell your agent your goal, like "I want to become a backend developer", and it writes a path of topics in order. Study takes the next one you haven't got down yet. |
| Knowledge graph | What your files and lessons cover, as one picture of the space that zooms like a map. Each topic is a figure of its facts, and a fact lights up as you get it right. |
| Progress | How ready you are for each deadline, and whether your confidence matches your results. |
| Homework | Attach the assignment and the teacher goes through it one problem at a time. It gives you hints but never the answer. |
| Mocks | Take a mock on any exam, quiz or interview deadline, timed or not. |
| Cheat sheets | Your agent makes a PDF cheat sheet for a deadline, and you tell it what to change. |
| Plugins | Small add-ons for a lesson or a space, like one that turns the question you're on into a meme. A plugin can't open your files. Add one in Settings or [make your own](docs/plugins/README.md). They're new, so how they work can still change. |
| Noise | Click Noise in the top bar for soft brown noise while you study. Your computer makes it, so there's no audio to download. |
| Calculator | End a calculation with `=` in any box and the answer shows up in grey. It does algebra, derivatives and integrals too. |
| Your agent's screen | Click your teacher's strip on the window's right edge to open it. You can ask your agent to set up spaces or add deadlines there. |

<table>
  <tr>
    <td width="50%"><img src="docs/assets/home.png" alt="Home in godspeed: the next deadline with a Continue button, the week of deadlines, an unfinished lesson and the topics to work on next"></td>
    <td width="50%"><img src="docs/assets/progress.png" alt="Progress for a space: how ready you are for the midterm, one square for each fact, and a chart of how sure you were against how often you were right"></td>
  </tr>
  <tr>
    <td align="center"><sub>Home</sub></td>
    <td align="center"><sub>Progress</sub></td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/assets/deadline.png" alt="A deadline page: how ready you are for the exam, the files that are on it, and the topics that still need work"></td>
    <td width="50%"><img src="docs/assets/files.png" alt="Files for a space: four lectures with how many of their facts you have studied, and the syllabus"></td>
  </tr>
  <tr>
    <td align="center"><sub>A deadline</sub></td>
    <td align="center"><sub>Files</sub></td>
  </tr>
</table>

## How it works

![How godspeed works: you study in the godspeed app, your own agent teaches inside it, and your data stays on your computer](docs/assets/how-godspeed-works.png)

The teacher figures out where your understanding stops, from your answers and how sure you were. It plans the steps from there to your next deadline, and each step builds on something you already get. You predict, read the explanation, then check yourself. After that you get problems where you have to pick the right idea on your own.

What you learn is saved as facts linked back to the lesson they came from, so the next lesson can build on them.

## Development

```bash
npm install
node scripts/fetch-model.mjs   # once
npm run dev                    # http://localhost:3000
npm run check                  # everything CI runs
```

`src/` is the React screens and `crates/` is the Rust server and the Tauri shell. The [development guide](docs/development.md) and [architecture](docs/architecture/README.md) have the rest. Bugs and requests go to [Issues](https://github.com/bayshores/godspeed/issues).

The fork follows the [upstream maintenance](openspec/specs/upstream-maintenance/spec.md) and [isolated release security](openspec/specs/isolated-release-security/spec.md) specifications.

## License

[AGPL-3.0](LICENSE). godspeed started as a fork of [LearnHarness](https://github.com/amosblomqvist/learnharness) by Amos Blomqvist, keeps its teaching method, and is under the same license.
