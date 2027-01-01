# Boardwalk: final decisions

31 December 2026, last changed 1 January 2027

- **Design:** https://claude.ai/artifact/1ZzPAmmChtaWpQNbYZAPdD
- **Original design files:** `docs/boardwalk-design`

## Product

- Build a task board plugin for [OpenIDEA](https://github.com/l0ng-ai/openidea), not a general agent plugin. OpenIDEA already has a built-in agent workspace.
- The name is **Boardwalk**, without "for Jira", because it isn't only for Jira. The plugin ID is `kemal.boardwalk`: OpenIDEA's marketplace wants the publisher's name in front.
- The interface is in English.
- It works with more than one task app. **Jira Cloud and Linear** come first; **Trello and YouTrack** are planned.
- Each project remembers its own task app and board.
- Jira is connected by signing in through the browser. An API token is the other way. Linear uses an API key.

## Core flow

One button on a card, "Start with Claude Code":

1. Creates the branch.
2. Moves the card to "In Progress".
3. Creates a Claude Code task in OpenIDEA's Agents list with the prompt filled in. **It is never sent automatically**; the user reviews it and sends it.

The user can choose another agent in the settings, or have Claude Code start at once in a terminal instead. After a start, the card has a button that leads back to the task or terminal.

## Branch

- The user chooses per card, and the last choice is remembered:
  - **Name it here:** the plugin creates the branch. The default name is `{key}-{summary}`, and it can be edited.
  - **Use my branch rule:** Claude Code creates the branch from the rule in `CLAUDE.md`. The plugin leaves Git alone.
- New branches start from the main branch, not from the branch that is checked out. The starting point can be changed.
- If there are uncommitted changes, the plugin asks before moving them.
- If the branch can't be created, the task app and the agent are not touched.

## Status

- If it isn't clear which status means "started", the plugin doesn't guess. It leaves the card alone and asks for a setting.
- If the task app requires extra fields for a move, the card stays where it is and the plugin names the fields.

## Prompt

- It comes from a fixed template, not from AI: a short instruction plus the card's title, description and acceptance criteria.
- It can be edited on the board before starting. The introduction and an extra note can be changed in the settings.
- Users can write their own prompt template and add their own placeholders. Their template is the whole prompt: nothing is added around it, and card text only where it says `{card}`.
- The built-in prompt assumes nothing about the user's setup.
- The built-in prompt says that `CLAUDE.md` and project rules take precedence.
- Card text is treated as untrusted, because other people can write it.

## Design

- The board picker lists the task apps, and each has its own connection form.
- Two views: **Board** (drag and drop) and **List** (grouped by status, sortable, status can be changed in the row).
- An icon in OpenIDEA's right tool window bar opens a compact side panel. From there, a button opens the full board in an editor tab. Changes in one show up in the other.
- Filters: search and assignee avatars.
- Cards can be grouped by parent or assignee, in both views. Dragging never changes the parent or the assignee.
- The subtasks of the cards on a Jira board are shown as cards too, whoever they are assigned to.
- An opened card lists its subtasks and links to its parent.
- An "On this branch" badge marks the card whose branch is checked out.
- A side panel shows the card's details, the start flow, the description, acceptance criteria and comments.
- It follows the IDE's light or dark theme.
- The icons and styling are original, not those of any task app.
- Not in this version: writing comments, creating cards, charts.

## Technical

- Rust for the plugin code, Vue for the interface.
- Every task app sits behind one shared interface. Adding one means a new file and its permissions; the board, branch and agent flow stay the same.
- Cards are read from Jira's new `/rest/software/1.0` addresses, because the old ones [stop working on 30 January 2027](https://community.atlassian.com/forums/discussion/3321684/jira-software-rest-agile-issue-list-apis-are-being-retired-migrate-before-30-january-2027).
- Jira leaves subtasks of team-managed projects out of its sprints, so they are requested separately, by parent.
- Logins, API tokens and keys are stored in the system keychain.
