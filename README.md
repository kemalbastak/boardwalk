# Boardwalk (OpenIDEA plugin)

Shows your board from Jira Cloud or Linear in OpenIDEA, as a board or as a sortable list. Filter by assignee or search, change status from either view, and see which card's branch you are on. One button on a card, in order:

1. Creates a branch for the card (or switches to it if it exists).
2. Moves the card to "In Progress", or to the started status you name in the settings.
3. Prepares an agent task with the description and acceptance criteria. The task is **not sent**: you review it in the Agents window and send it yourself.

## Install

You need OpenIDEA 0.1.63 or later.

With the package file, `kemalbastak.boardwalk-0.1.0.oiplugin`, you don't need Rust. Open Settings > Plugins, choose "Install Plugin from Package File…" in the gear menu and pick the file. The package is unsigned, so OpenIDEA warns you about that.

To build it yourself instead, install Rust through rustup and run this in the project folder:

```sh
cargo install --locked --git https://github.com/l0ng-ai/openidea --tag v0.1.63 ide-host --bin openidea-plugin
openidea-plugin build
openidea-plugin link
```

Then, in OpenIDEA:

1. Settings > Plugins > Boardwalk > Review Permissions: grant the network permission for the task apps you use, plus Git and agents.
2. Click the Boardwalk icon in the right tool window bar to open the side panel. For the full board in an editor tab, use the panel's "Open full board" button or Find Action > "Boardwalk: Open Board".
3. Pick your task app and connect it. Linear needs a personal API key with read and write access (Settings > Security & access). Jira needs your address, email and an API token: create the token at id.atlassian.com > Security > API tokens with "Create API token" (not the one "with scopes").

## Where the branch name and prompt come from

No AI is involved. Both come from templates, and you can edit both on the card before you start.

- Branch: `{key}-{summary}`. Change it with the setting "Branch name format" (`{type}` also works). A format without `{key}` is ignored.
- Starting point of a new branch: what you enter in "Start from", otherwise the setting "Start new branches from", otherwise the main branch (`origin/HEAD`, `origin/main`, `origin/master`, `main` or `master`, in that order). If none is found, no branch is created and the error asks you to fill in the field or the setting. The plugin doesn't fetch.
- Prompt: introduction + the card's description and acceptance criteria + your extra note. Change the introduction and the note with the settings "Prompt introduction" and "Note added to every prompt". With any introduction, the prompt says that your CLAUDE.md and project rules take precedence.
- Your own prompt: write it in the setting "Prompt template". Leave the setting empty to keep the built-in prompt. The board shows the filled-in prompt, and you can edit it there before you start.
  - `{key}`, `{url}` and `{app}` become the card's key, its link without the title part and the task app's name.
  - `{card}` becomes the card's title, description and acceptance criteria. Only the first `{card}` is filled. Without one, the card goes at the end.
  - The plugin always adds the sentence that your CLAUDE.md and project rules take precedence before your text, and always puts the card in a marked block with a warning.
  - "Note added to every prompt" is still added at the end. "Prompt introduction" isn't used.
  - A template longer than 20,000 characters is cut there, and the prompt says so.
- If your CLAUDE.md has a branch rule, choose "Use my branch rule". The plugin then leaves Git alone and tells the agent to create the branch by that rule. The choice is remembered.

## Behaviour

- If the branch can't be created, neither the task app nor the agent is touched.
- If there are uncommitted changes, it asks first. If you agree, they come with you to the card's branch.
- The card moves to the status named in the setting "Status to move to on start". With the setting empty, it moves to a status called In Progress, Devam ediyor, Yapılıyor, In Development or Geliştiriliyor. If the card can move, but not to such a status, it stays and the message names the setting.
- A card that is already in a started status stays where it is.
- If Jira requires fields for a move (such as Resolution) or rejects one, the card stays and the message names the field.
- If the card can't be moved, the agent task is still prepared.
- Acceptance criteria in their own Jira field are recognised by the name "Acceptance Criteria" or "Kabul kriteri".

## Security

- The token is kept in the system keychain. Requests only go to `*.atlassian.net` and `api.linear.app`. A new login is tested before it replaces the stored one.
- Other people write card text, and it goes to the agent. The prompt keeps it in a marked block and warns the agent about it, which doesn't guarantee that the agent complies. A new agent task may run commands without asking. Read the prompt before sending and choose a mode that asks for approval.
- The package is unsigned, so OpenIDEA can't check who built it. Install only a file from someone you trust.

## Development

- `src/`: Rust. `cargo test` runs against a mock IDE, a mock Jira and a mock Linear.
- `ui/`: Vue. `cd ui && npm install && npm run dev` prints a local address that shows it in a browser with sample data. `npm test` runs the UI tests and `npm run build` writes to `web/`.
- Package: `openidea-plugin build`, then `openidea-plugin pack --out dist/kemalbastak.boardwalk-0.1.0.oiplugin`.

## Adding a task app

Each app is one file in `src/trackers/`. `mod.rs` describes the interface.

1. Copy `linear.rs` as a starting point. Fill in the connection form's fields and the seven functions of `Tracker`: `name`, `me`, `boards`, `board`, `issue`, `moves` and `apply`.
2. In `mod.rs`, add the `mod` line and the line in `ALL`.
3. Add its `net:` permission and its secret to `plugin.toml`.

The board, list, connection form, branch and agent flow need no change. Trello and YouTrack are planned.

## Limits

Jira Cloud and Linear, one account of each. Each project uses one board. No writing comments, creating cards or swimlanes. Jira API tokens "with scopes" don't work. A board shows up to 1,000 cards (on a Jira board with sprints, up to 1,000 per active sprint) and says when some are left out. Jira card lists use the new `/rest/software/1.0` addresses.

Not affiliated with Atlassian or Linear.
