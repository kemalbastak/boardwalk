# Boardwalk (OpenIDEA plugin)

Shows your board from Jira Cloud or Linear in OpenIDEA, as a board or as a sortable list. Filter by assignee or search, change status from either view, group the cards by parent or assignee, and see which card's branch you are on. For Jira you sign in through your browser or use an API token. For Linear you use an API key. One button on a card, in order:

1. Creates a branch for the card (or switches to it if it exists).
2. Moves the card to "In Progress", or to the started status you name in the settings.
3. Gives your coding agent the description and acceptance criteria. With the setting "Start in" at "Agents window" (the default), it prepares an agent task that is **not sent**: you review it in the Agents window and send it yourself. With "Terminal", Claude Code starts working at once.

## Install

You need OpenIDEA 0.1.63 or later.

With the package file, `boardwalk-1.1.1.oiplugin`, from the Releases page of this repository, you don't need Rust. Open Settings > Plugins, choose "Install Plugin from Package File…" in the gear menu and pick the file. The package is unsigned, so OpenIDEA warns you about that.

To build it yourself instead, install Rust through rustup and run this in the project folder:

```sh
cargo install --locked --git https://github.com/l0ng-ai/openidea --tag v0.1.63 ide-host --bin openidea-plugin
openidea-plugin build
openidea-plugin link
```

Then, in OpenIDEA:

1. Settings > Plugins > Boardwalk > Review Permissions: grant Git, agents and the network permissions for the way you connect. That button is gone once you have confirmed the plugin. From then on, change any permission under "Permissions" on the same page. Sign in with Jira needs `auth.atlassian.com` and `mcp.atlassian.com`, a Jira API token needs `*.atlassian.net`, and Linear needs `api.linear.app`. Grant `clipboard` if you want to copy a card's link with "Copy link". Two more permissions are only for extra features, and OpenIDEA rates both as high risk, so you can leave them off until you need them.
   - `ide.commands`: the "Open agent task" button on a card. OpenIDEA describes this permission as running any IDE action; Boardwalk runs only `agents.openTask`. Without it, open the task yourself in the Agents window.
   - `process:claude`: runs Claude Code in a terminal tab when "Start in" is "Terminal". Without it, starting in the Agents window works as before.
2. Click the Boardwalk icon in the right tool window bar to open the side panel. For the full board in an editor tab, use the panel's "Open full board" button or Find Action > "Boardwalk: Open Board".
3. Pick your task app, connect it, then pick the board.
   - Jira: press "Sign in with Jira", allow access on the page that opens in your browser, and pick the site if you are asked. There is nothing to copy. If that page shows an error, reload it. If that doesn't help, cancel and use an API token. A sign-in that isn't finished within 5 minutes ends.
   - Jira with an API token: press "Use an API token instead" and enter your address, email and token. Create the token at id.atlassian.com > Security > API tokens with "Create API token" (not the one "with scopes"). Use this way if your company blocks the sign-in.
   - Linear: enter a personal API key with read and write access (Settings > Security & access).

## Where the branch name and prompt come from

No AI is involved. Both come from templates, and you can edit both on the card before you start.

- Branch: `{key}-{summary}`. Change it with the setting "Branch name format" (`{type}` also works). A format without `{key}` is ignored.
- Starting point of a new branch: what you enter in "Start from", otherwise the setting "Start new branches from", otherwise the main branch (`origin/HEAD`, `origin/main`, `origin/master`, `main` or `master`, in that order). If none is found, no branch is created and the error asks you to fill in the field or the setting. The plugin doesn't fetch.
- Prompt: introduction + the card's description and acceptance criteria + your extra note. Change the introduction and the note with the settings "Prompt introduction" and "Note added to every prompt". With any introduction, the prompt says that your CLAUDE.md and project rules take precedence.
- Your own prompt: write it in the setting "Prompt template". Leave the setting empty to keep the built-in prompt. The board shows the filled-in prompt, and you can edit it there before you start.
  - `{key}`, `{url}` and `{app}` become the card's key, its link (cut right after the key) and the task app's name.
  - `{card}` becomes the card's title, description and acceptance criteria. Only the first `{card}` is filled. Without one, the card goes at the end.
  - The plugin always adds the sentence that your CLAUDE.md and project rules take precedence before your text, and always puts the card in a marked block with a warning.
  - "Note added to every prompt" is still added at the end. "Prompt introduction" isn't used.
  - A template longer than 20,000 characters is cut there, and the prompt says so.
  - To add your own placeholders, turn on "Show placeholders" under Settings > Plugins > Boardwalk and add a row to the table "Your placeholders". A row with the Name `tests` and the Text "Run the tests before you finish" fills every `{tests}` in the template. "Show placeholders" only shows or hides the list of built-in placeholders and your table: hidden rows still fill the prompt.
    - A row named `key`, `url` or `app` replaces that value in the template, not in the card block. `card` can't be replaced.
    - A name has 1 to 32 characters (A–Z, a–z, 0–9, - and _), and capital letters matter. Braces and spaces that you type around it in the table are dropped. If two rows have the same name, the first one counts.
    - An empty text removes the placeholder. Placeholders inside a text aren't filled, and a `{name}` that is neither built in nor in your table stays as typed.
    - The limits are 2,000 characters per text, the first 50 usable rows and 20,000 characters added to one prompt. No text is cut: a row over a limit isn't used, and a placeholder over the last limit stays as typed.
    - Rows fill "Prompt template" only, not the introduction, the note, card text or what you type on the board.
    - A row that can't be used, or a placeholder that the last limit leaves unfilled, is listed under the prompt with the reason. Start still works.
  - A `placeholders` table in the project's `.openidea/settings.toml` replaces yours as a whole. Each row needs both `name` and `text`, otherwise OpenIDEA ignores that table and yours is off in that project too. The list under the prompt can then be about the project's rows: change those under "This project" in Settings, not on the Global page.
  - The texts in these rows are instructions to the agent. In a repository you don't know, read them as you would its CLAUDE.md. With a start in the terminal, `@path` in a row's text makes Claude Code read that file, and a separate word `/name` counts as your permission to run that skill.
- With "Start in" at "Terminal", card text can't use Claude Code's `@` and `/` syntax. The card shows the prompt with these spaces added.
  - An `@` in card text gets a space behind it, so a card can't pull in files. Addresses such as `name@example.com` stay.
  - A word such as `/deploy` gets a space behind its `/`, so a card can't give Claude Code your permission to run one of your skills. Paths such as `/api/users` stay.
  - An `@` or `/name` that you type yourself, in the settings or on the card, still works.
- If your CLAUDE.md has a branch rule, choose "Use my branch rule". The plugin then leaves Git alone and tells the agent to create the branch by that rule. The choice is remembered.

## Agent and where it starts

The setting "Agent" is a drop-down of the agents built into OpenIDEA, with Claude Code as the default. For an agent you added in OpenIDEA, choose "Other" and enter its id in "Agent id". With "Other" and an empty "Agent id", nothing starts. An agent id that you typed into this setting before and that isn't in the list reads as Claude Code, so choose "Other" and enter it again.

The setting "Start in" has two choices:

- "Agents window" (default): Boardwalk prepares an agent task with the prompt filled in. It waits until you send it.
- "Terminal": Claude Code starts working at once in a terminal tab, under your own Claude Code permission mode. There is no review step and card text reaches Claude Code right away, so check the prompt on the card before you click.

"Terminal" has these conditions. If one isn't met, the message says so, and no branch is created and no card is moved.

- "Agent" is Claude Code.
- The project is not on Windows. A prompt with card text can't be passed safely to `claude.cmd` there.
- The project is trusted in OpenIDEA.
- `process:claude` is allowed and `claude` is installed.
- The prompt is at most 4096 bytes. A card with a long description may not fit: shorten the prompt or use the Agents window. Nothing is cut.

To use another `claude` executable, press "Choose executable…" at `process:claude` under Settings > Plugins > Boardwalk. After an update of Claude Code, OpenIDEA may ask you to approve it again. "Reset executable" in the same place approves the default `claude` again.

After a start, the card has a button to get back to it:

- "Open agent task": a task was created from this card. Boardwalk can't see whether you sent or deleted it.
- "Open terminal": works only while the terminal runs in this window.

"Start again" on the card makes a new task or terminal.

## Groups and subtasks

The drop-down next to "Board" and "List" groups the cards by parent (a story, an epic or a Linear project) or by assignee. Each group can be folded and shows how many of its cards on the board are done. The choice is remembered per project.

In a grouped board, dragging changes a card's column only. Dropping it in another group does nothing, so a drag never changes a parent or an assignee.

An opened card lists its subtasks with their status. Click one to open it, or click the parent to go back up. For an epic, the list holds only the cards that are on your board.

Jira leaves the subtasks of team-managed projects out of its sprints. Boardwalk asks for them separately and shows the subtasks of every card on your board, whoever the card or the subtask is assigned to. If that fails, the board still opens and says that subtasks may be missing.

## Behaviour

- If the branch can't be created, neither the task app nor the agent is touched.
- If there are uncommitted changes, it asks first. If you agree, they come with you to the card's branch.
- The card moves to the status named in the setting "Status to move to on start". With the setting empty, it moves to a status called In Progress, Devam ediyor, Yapılıyor, In Development or Geliştiriliyor. If the card can move, but not to such a status, it stays and the message names the setting.
- A card that is already in a started status stays where it is.
- If Jira requires fields for a move (such as Resolution) or rejects one, the card stays and the message names the field.
- If the card can't be moved, the agent task is still prepared, or Claude Code still starts in the terminal.
- Acceptance criteria in their own Jira field are recognised by the name "Acceptance Criteria" or "Kabul kriteri".
- A Jira browser sign-in renews itself when it expires.
- With a browser sign-in, Atlassian's service gives the name of the status a move leads to but not its id, so Boardwalk matches it to your board by name. If a name doesn't single out one status on the board, dragging a card or changing its status can leave the card where it is, and the message lists the statuses Jira offers.

## Security

- Tokens and keys are kept in the system keychain. The plugin talks to Atlassian and Linear directly, with no server in between. A new login is tested before it replaces the stored one.
- "Sign in with Jira" asks to see who you are, to stay signed in, and to read and change Jira work items. It asks for no delete or admin access and for no other Atlassian product. Boardwalk moves a card only when you drag it, change its status or start work on it.
- To revoke a browser sign-in, choose "Change board", then "Disconnect Jira". If Atlassian doesn't confirm it, Boardwalk says so, and you can remove Boardwalk under connected apps in your Atlassian account.
- Requests only go to these hosts, and you need only the ones for the way you connect:
  - `auth.atlassian.com`: signing in with Jira.
  - `mcp.atlassian.com`: Atlassian's MCP service, used to sign in and then to load and move cards.
  - `*.atlassian.net`: Jira with an API token.
  - `api.linear.app`: Linear.
- Other people write card text, and it goes to the agent. The prompt keeps it in a marked block and warns the agent about it, which doesn't guarantee that the agent complies. A new agent task may run commands without asking. Read the prompt before sending and choose a mode that asks for approval. A start in the terminal has no such step: Claude Code gets the prompt when you click, under your own permission mode. Boardwalk starts Claude Code with the prompt and no options.
- For the buttons that reopen a start, Boardwalk remembers on your machine, per project, the card key, the task app and the id of the task or terminal. It stores no prompt and no card text there.
- The package is unsigned, so OpenIDEA can't check who built it. Install only a file from someone you trust.

## Development

- `src/`: Rust. `cargo test` runs against a mock IDE, a mock Jira and a mock Linear.
- `ui/`: Vue. `cd ui && npm install && npm run dev` prints a local address that shows it in a browser with sample data. `npm test` runs the UI tests and `npm run build` writes to `web/`.
- Package: `openidea-plugin build`, then `openidea-plugin pack --out dist/boardwalk-1.1.1.oiplugin`.

## Adding a task app

Each app is one file in `src/trackers/`. `mod.rs` describes the interface.

1. Copy `linear.rs` as a starting point. Fill in the connection form's fields and the seven functions of `Tracker`: `name`, `me`, `boards`, `board`, `issue`, `moves` and `apply`.
2. In `mod.rs`, add the `mod` line and the line in `ALL`.
3. Add its `net:` permission and its secret to `plugin.toml`.

A browser sign-in is optional. To offer one, set `Spec.browser` to a `Browser` (`rovo.rs` is Jira's), whose `open` gives the `Tracker` to use after that sign-in, and add its hosts and its two secrets to `plugin.toml`. Without one, leave it `None`.

The board, list, connection form, branch and agent flow need no change. Trello and YouTrack are planned.

## Limits

Jira Cloud and Linear, one account of each. Each project uses one board. No writing comments or creating cards. A Linear card lists up to 50 subtasks. The browser sign-in is for Jira only. Linear uses an API key. Signed in through the browser, loading and moving cards depend on Atlassian's MCP service. Jira API tokens "with scopes" don't work. A start in the terminal works with Claude Code only, not on Windows, and takes prompts of up to 4096 bytes.

A board shows up to 1,000 cards and says when some are left out. On a Jira board with sprints, an API token loads up to 1,000 per active sprint, and a browser sign-in up to 1,000 in total. With an API token, Jira card lists use the new `/rest/software/1.0` addresses.

Dragging a card, the "Copy link" button, the "Open agent task" button, the start in a terminal and Boardwalk's settings page haven't been tried in a running OpenIDEA. Subtasks haven't been tried with a real Jira or Linear account. If Atlassian's service leaves them out after a browser sign-in, a card lists only the subtasks that are on your board.

Not affiliated with Atlassian or Linear.
