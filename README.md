# Boardwalk

Your Jira Cloud or Linear board inside [OpenIDEA](https://github.com/l0ng-ai/openidea). Pick a card, press one button, and your coding agent is ready to work on it.

The button on a card does three things, in this order:

1. Creates a branch for the card, or switches to it if it exists.
2. Moves the card to "In Progress", or to the status you name in the settings.
3. Gives your coding agent the card's description and acceptance criteria. By default it prepares a task that is **not sent**: you review it in the Agents window and send it yourself.

![The board with cards in four columns](screenshots/board.png)

On the board you can also:

- switch between a board and a sortable list
- drag a card to another column, or change its status on the card or in the list
- group the cards by parent or assignee, and see a card's subtasks
- filter by assignee, or search
- see which card's branch you are on
- copy a card's link

## Install

You need OpenIDEA 0.1.63 or later.

1. In OpenIDEA, open Settings > Plugins > Marketplace, search for "Boardwalk" and install it.
2. If it isn't listed there, download `kemal.boardwalk-<version>.oiplugin` from the [latest release](../../releases/latest). Then choose "Install Plugin from Package File…" in the gear menu of Settings > Plugins and pick the file.
3. Open Settings > Plugins > Boardwalk > "Review Permissions" and grant the ones you need (see the table below).
4. Click the Boardwalk icon in the right tool window bar. For the full board in an editor tab, press "Open full board" or use Find Action > "Boardwalk: Open Board".
5. Pick your task app, connect it, then pick a board. Each project remembers its own board.

**Coming from version 1.1.2 or earlier?** The plugin id changed from `boardwalk` to `kemal.boardwalk`, so OpenIDEA treats it as another plugin. Uninstall the old one, then connect your task app, pick your board and enter your settings again.

### Permissions

"Review Permissions" is gone once you have confirmed the plugin. After that, change any permission under "Permissions" on the same page.

| Permission | Needed for |
|---|---|
| `auth.atlassian.com` and `mcp.atlassian.com` | Jira, with "Sign in with Jira" |
| `*.atlassian.net` | Jira, with an API token |
| `api.linear.app` | Linear |
| `process:git` | creating the branch |
| `agents` | preparing the agent task |
| `clipboard` | "Copy link" |
| `ide.commands` | "Open agent task" |
| `process:claude` | starting Claude Code in a terminal |

OpenIDEA rates `process:git`, `process:claude` and `ide.commands` as high risk. Boardwalk runs `git` only to read the state of your repository and to create or switch to a card's branch. The other two are for extra features, so you can leave them off until you need them. OpenIDEA describes `ide.commands` as running any IDE action; Boardwalk runs only `agents.openTask`.

### Connect Jira or Linear

- **Jira, in the browser:** press "Sign in with Jira", allow access on the page that opens, and pick the site if you are asked. There is nothing to copy. If that page shows an error, reload it. A sign-in that isn't finished within 5 minutes ends.
- **Jira, with an API token:** use this if your company blocks the sign-in. Press "Use an API token instead" and enter your Jira address, email and token. Create the token at id.atlassian.com > Security > API tokens with "Create API token", not the one "with scopes".
- **Linear:** enter a personal API key with read and write access (Settings > Security & access in Linear).

## Groups and subtasks

The drop-down next to "Board" and "List" groups the cards by parent (a story, an epic or a Linear project) or by assignee. Each group can be folded and shows how many of its cards are done. That number counts every card of the group on the board, also the ones a filter hides. The choice is remembered per project.

In a grouped board, dragging changes a card's column only. Dropping it in another group does nothing, so a drag never changes a parent or an assignee.

On a Jira board, the subtasks of every card on the board are shown as cards too, whoever they or their parent are assigned to. Team-managed projects leave subtasks out of their sprints, so Boardwalk asks for them separately. If that fails, the board still opens and says that subtasks may be missing.

An opened card lists its subtasks with their status. Click one to open it, or click the parent to go back up. For an epic, the list holds only the cards that are on your board.

## Starting work on a card

No AI is involved in the branch name or the prompt. Both come from templates, and you can edit both on the card before you start.

### Branch

- The name is `{key}-{summary}`. Change it with the setting "Branch name format" (`{type}` also works). A format without `{key}` is ignored.
- A new branch starts from what you enter in "Start from", otherwise from the setting "Start new branches from", otherwise from the main branch (`origin/HEAD`, `origin/main`, `origin/master`, `main` or `master`, in that order). If none is found, no branch is created and the error asks you to fill in the field or the setting. Boardwalk doesn't fetch.
- If there are uncommitted changes, it asks first. If you agree, they come with you to the card's branch.
- If the branch can't be created, neither the task app nor the agent is touched.
- If your CLAUDE.md has a branch rule, choose "Use my branch rule". Boardwalk then leaves Git alone and tells the agent to create the branch by that rule. The choice is remembered.

### Status

- The card moves to the status in the setting "Status to move to on start". With the setting empty, it moves to a status called In Progress, Devam ediyor, Yapılıyor, In Development or Geliştiriliyor. If the card can move, but not to such a status, it stays and the message names the setting.
- A card that is already in a started status stays where it is.
- If Jira requires fields for a move (such as Resolution) or rejects one, the card stays and the message names the field.
- If the card can't be moved, the agent still gets its task.

### Agent

The setting "Agent" lists the agents built into OpenIDEA, with Claude Code as the default. For an agent you added in OpenIDEA, choose "Other" and enter its id in "Agent id". With "Other" and an empty "Agent id", nothing starts.

The setting "Start in" has two choices:

- **Agents window** (default): Boardwalk prepares an agent task with the prompt filled in. It waits until you send it.
- **Terminal:** Claude Code starts working at once in a terminal tab, under your own Claude Code permission mode. There is no review step, so check the prompt on the card before you click.

"Terminal" has these conditions. If one isn't met, the message says so, and no branch is created and no card is moved.

- "Agent" is Claude Code.
- The project is not on Windows. A prompt with card text can't be passed safely to `claude.cmd` there.
- The project is trusted in OpenIDEA.
- `process:claude` is allowed and `claude` is installed.
- The prompt is at most 4096 bytes. A card with a long description may not fit: shorten the prompt or use the Agents window. Nothing is cut.

To use another `claude` executable, press "Choose executable…" at `process:claude` under Settings > Plugins > Boardwalk. After an update of Claude Code, OpenIDEA may ask you to approve it again. "Reset executable" in the same place approves the default `claude` again.

After a start, the card has a button to get back to it: "Open agent task", or "Open terminal" while that terminal runs in this window. Boardwalk can't see whether you sent or deleted a task. "Start again" makes a new one.

## The prompt

The built-in prompt is an introduction, the card's title, description and acceptance criteria, and your extra note. Change the introduction and the note with the settings "Prompt introduction" and "Note added to every prompt".

The built-in prompt also says that your CLAUDE.md and project rules take precedence. Card text always comes in a marked block with a warning, because other people can write it.

### Your own template

Write it in the setting "Prompt template". It replaces the built-in prompt completely: `{url} please investigate this task` sends the link and those words, nothing else. Only two texts can still be added: "Note added to every prompt" at the end, if you filled it in, and the branch instructions at the start, if you chose "Use my branch rule" on the card. "Prompt introduction" isn't used.

The card shows the filled-in prompt before you start. If a card was open while you changed the setting, close it and open it again. A prompt you edited on a card stays as you wrote it until you press "Reset to template".

- `{key}`, `{url}` and `{app}` become the card's key, its link (cut right after the key) and the task app's name.
- `{card}` becomes the marked block with the card's title, description and acceptance criteria. Only the first `{card}` is filled. Without one, no card text is added.
- A template longer than 20,000 characters is cut there, and the prompt says so.

### Your own placeholders

- To add your own placeholders, turn on "Show placeholders" under Settings > Plugins > Boardwalk and add a row to the table "Your placeholders". A row with the Name `tests` and the Text "Run the tests before you finish" fills every `{tests}` in the template. "Show placeholders" only shows or hides the list of built-in placeholders and your table: hidden rows still fill the prompt.
  - A row named `key`, `url` or `app` replaces that value in the template, not in the card block. `card` can't be replaced.
  - A name has 1 to 32 characters (A–Z, a–z, 0–9, - and _), and capital letters matter. Braces and spaces that you type around it in the table are dropped. If two rows have the same name, the first one counts.
  - An empty text removes the placeholder. Placeholders inside a text aren't filled, and a `{name}` that is neither built in nor in your table stays as typed.
  - The limits are 2,000 characters per text, the first 50 usable rows and 20,000 characters added to one prompt. No text is cut: a row over a limit isn't used, and a placeholder over the last limit stays as typed.
  - Rows fill "Prompt template" only, not the introduction, the note, card text or what you type on the board.
  - A row that can't be used, or a placeholder that the last limit leaves unfilled, is listed under the prompt with the reason. Start still works.
- A `placeholders` table in the project's `.openidea/settings.toml` replaces yours as a whole. Each row needs both `name` and `text`, otherwise OpenIDEA ignores that table and yours is off in that project too. The list under the prompt can then be about the project's rows: change those under "This project" in Settings, not on the Global page.
- The texts in these rows are instructions to the agent. In a repository you don't know, read them as you would its CLAUDE.md. With a start in the terminal, `@path` in a row's text makes Claude Code read that file, and a separate word `/name` counts as your permission to run that skill.

### Card text in the terminal

With "Start in" at "Terminal", card text can't use Claude Code's `@` and `/` syntax. The card shows the prompt with these spaces added.

- An `@` in card text gets a space behind it, so a card can't pull in files. Addresses such as `name@example.com` stay.
- A word such as `/deploy` gets a space behind its `/`, so a card can't give Claude Code your permission to run one of your skills. Paths such as `/api/users` stay.
- An `@` or `/name` that you type yourself, in the settings or on the card, still works.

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
- Packages are signed with the publisher key of `kemal` from version 1.2.0 on, so OpenIDEA can tell whether a file was changed.

## Limits

- Jira Cloud and Linear only, with one account of each and one board per project.
- No writing comments and no creating cards.
- A board shows up to 1,000 cards, plus the subtasks of those cards in Jira, and says when some are left out. With sprints, an API token loads up to 1,000 cards per active sprint, and a browser sign-in up to 1,000 in total.
- An opened Linear card lists up to 50 subtasks.
- With a browser sign-in, loading and moving cards depend on Atlassian's MCP service. It gives the name of the status a move leads to but not its id, so Boardwalk matches it to your board by name. If a name doesn't single out one status, the card can stay where it is, and the message lists the statuses Jira offers.
- Acceptance criteria in their own Jira field are recognised by the name "Acceptance Criteria" or "Kabul kriteri".
- These are covered by automated tests but haven't been confirmed in a running OpenIDEA: "Copy link", "Open agent task", the start in a terminal, your own placeholders, and Linear.

## Development

- `src/`: Rust. `cargo test` runs against a mock IDE, a mock Jira and a mock Linear.
- `ui/`: Vue. `cd ui && npm install && npm run dev` prints a local address that shows the board in a browser with sample data. `npm test` runs the UI tests and `npm run build` writes to `web/`.

To build and try the plugin, install Rust through rustup, then run this in the project folder:

```sh
cargo install --locked --git https://github.com/l0ng-ai/openidea --tag v0.1.63 ide-host --bin openidea-plugin
openidea-plugin build
openidea-plugin link
```

To make a package, run `openidea-plugin pack --out dist/kemal.boardwalk-<version>.oiplugin` after the build.

## Adding a task app

Each app is one file in `src/trackers/`. `mod.rs` describes the interface.

1. Copy `linear.rs` as a starting point. Fill in the connection form's fields and the seven functions of `Tracker`: `name`, `me`, `boards`, `board`, `issue`, `moves` and `apply`.
2. In `mod.rs`, add the `mod` line and the line in `ALL`.
3. Add its `net:` permission and its secret to `plugin.toml`.

A browser sign-in is optional. To offer one, set `Spec.browser` to a `Browser` (`rovo.rs` is Jira's), whose `open` gives the `Tracker` to use after that sign-in, and add its hosts and its two secrets to `plugin.toml`. Without one, leave it `None`.

The board, list, connection form, branch and agent flow need no change. Trello and YouTrack are planned.

Not affiliated with Atlassian or Linear.
