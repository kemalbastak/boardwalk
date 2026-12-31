# Boardwalk (OpenIDEA plugin)

Shows your board from Jira Cloud or Linear in OpenIDEA, as a board or as a sortable list. Filter by assignee or search, change status from either view, and see which card's branch you are on. One button on a card, in order:

1. Creates a branch for the card (or switches to it if it exists).
2. Moves the card to "In Progress".
3. Prepares an agent task with the description and acceptance criteria. The task is **not sent**: you review it in the Agents window and send it yourself.

## Install

You need OpenIDEA 0.1.60 or later and Rust installed through rustup.

```sh
cargo install --locked --git https://github.com/l0ng-ai/openidea --tag v0.1.63 ide-host --bin openidea-plugin
openidea-plugin build
openidea-plugin link
```

Run the last two in this folder. Then, in OpenIDEA:

1. Settings > Plugins > Boardwalk > Review Permissions: grant the network permission for the task apps you use, plus Git and agents.
2. Click the Boardwalk icon in the right tool window bar to open the side panel. For the full board in an editor tab, use the panel's "Open full board" button or Find Action > "Boardwalk: Open Board".
3. Pick your task app and connect it. Linear needs a personal API key (Settings > Security & access). Jira needs your address, email and an API token: create the token at id.atlassian.com > Security > API tokens with "Create API token" (not the one "with scopes").

## Where the branch name and prompt come from

No AI is involved. Both come from templates, and both can be edited on the board.

- Branch: `{key}-{summary}`. Change the format in the settings (`{type}` also works).
- Starting point: the branch in the settings, otherwise `origin/HEAD`, otherwise main or master. The plugin doesn't fetch.
- Prompt: introduction + the card's description and acceptance criteria + your extra note. The introduction and the note can be changed in the settings.
- If your CLAUDE.md has a branch rule, choose "Use my branch rule". The plugin then leaves Git alone and Claude Code applies the rule. The choice is remembered.

## Behaviour

- If the branch can't be created, neither the task app nor the agent is touched.
- If there are uncommitted changes, it asks first. If you agree, they come with you to the new branch.
- If it isn't sure which status to use, it leaves the card alone and asks for the setting "Status to move to on start".
- If a transition has required fields (such as Resolution), it doesn't move the card and names the field.
- Acceptance criteria in their own field are recognised by the name "Acceptance Criteria" or "Kabul kriteri".

## Security

- The token is kept in the system keychain. Requests only go to `*.atlassian.net` and `api.linear.app`.
- Other people write card text, and it goes to the agent. In OpenIDEA 0.1.64, new agent tasks run commands without asking by default (openidea#15243). Read the prompt before sending and choose a mode that asks for approval.

## Development

- `src/`: Rust. `cargo test` runs against a mock IDE, a mock Jira and a mock Linear.
- `ui/`: Vue. `cd ui && npm install && npm run dev` opens it in a browser with sample data. `npm run build` writes to `web/`.

## Adding a task app

Each app is one file in `src/trackers/`. `mod.rs` describes the interface: who am I, list boards, load a board, read a card, list possible moves, move a card.

1. Copy `linear.rs` as a starting point and fill in the six functions and the connection form's fields.
2. Add it to `ALL` in `mod.rs`.
3. Add its `net:` permission and its secret to `plugin.toml`.

The board, list, connection form, branch and agent flow need no change. Trello and YouTrack are planned.

## Limits

Jira Cloud and Linear, one account of each. Each project uses one board. No writing comments, creating cards or swimlanes. Card lists use the new `/rest/software/1.0` addresses.

Not affiliated with Atlassian or Linear.
