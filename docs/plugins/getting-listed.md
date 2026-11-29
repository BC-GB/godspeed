# Getting listed

How a plugin gets on the list Settings, Plugins shows. [README.md](README.md) says what a plugin is.

The reviewed list is `plugins.json` in <https://github.com/bayshores/godspeed-plugins>. Settings, Plugins reads it each time the tab opens and shows its plugins under Add. When it can't be read, the last list read since startup shows.

Each new entry names a GitHub repository, a release tag and the full commit ID the listing reviewer checked. Godspeed downloads the archive for that commit. The original Memes listing uses the reviewed commit recorded in the app until the catalog supplies its own pin. An installed plugin changes only when the learner clicks Update.

1. Your own repository. Tag a version, then open a pull request that adds your entry to `plugins.json`. `manifest.json` sits at the top of your repository.
2. A folder in the list repository. Submit a pull request that adds or updates the plugin folder. After it merges, tag the merge commit and submit the `plugins.json` entry with that commit and the folder's `path`.

Along with the source fields, copy `id`, `name`, `description`, `lesson` and `space` (whichever it has), `uses` and `network` from `manifest.json` at the reviewed commit. The Add sheet shows the name, description, where the plugin shows and what it uses before any download. The commit IDs below are examples.

```json
{
	"version": 1,
	"plugins": [
		{
			"repo": "808arc/meme-plugin",
			"tag": "v0.2.0",
			"commit": "0123456789abcdef0123456789abcdef01234567",
			"id": "memes",
			"name": "Memes",
			"description": "Turns the question into a meme.",
			"lesson": { "label": "Memes" },
			"uses": ["agent"],
			"network": ["api.memegen.link"]
		},
		{
			"repo": "bayshores/godspeed-plugins",
			"tag": "word-count-v1.0.0",
			"commit": "1234567890abcdef1234567890abcdef12345678",
			"path": "word-count",
			"id": "word-count",
			"name": "Word count",
			"description": "Counts the words in your last answer.",
			"lesson": { "label": "Words" },
			"uses": [],
			"network": []
		}
	]
}
```

| Rule | Value |
|---|---|
| `repo` | `owner/name`, as on GitHub. |
| `tag` | Release label made of letters, digits, `.`, `_`, `+` and `-`, like `v0.2.0`. |
| `commit` | Required. The full commit ID in 40 lowercase hexadecimal characters, as shown by `git rev-parse 'v0.2.0^{commit}'`. |
| `path` | Optional. One top-level folder of 1 to 64 lowercase letters, digits and `-`. When set, the folder and its `manifest.json` must exist at the reviewed commit. Otherwise the whole repository is the plugin. |
| The commit's zip | Godspeed removes the wrapping folder and skips hidden files such as `.github`. It refuses a zip that would write outside the plugin's folder. |
| The copied fields | Checked by [the manifest's rules](manifest.md). |
| The manifest at the commit | Its `id`, `uses`, `network`, `lesson` and `space` must match the reviewed entry before Godspeed replaces the plugin. |
| The list | An entry that breaks a rule is left out; of two with one id the first is kept. A list that isn't JSON, has a `version` other than 1 or is over 256 KB reads as empty. |
