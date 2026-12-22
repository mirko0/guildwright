![Guildwright: build your server by asking](assets/banner.png)

# Guildwright

Set up and manage Discord servers by talking to an AI. Guildwright is a Discord bot and an [MCP](https://modelcontextprotocol.io) server in one program, for Claude and other MCP clients.

> Make a support server for my plugins: channels per product, a forum with tags, rules, and a message where members pick which updates they want.

- **66 tools** for channels, roles, permissions, onboarding, AutoMod, events, emoji, webhooks, moderation and messages. See [the full list](docs/TOOLS.md).
- **Interfaces for members:** role pickers, application forms and support tickets, described in plain words. See [below](#interfaces-for-members).
- **Your permissions, not the bot's:** the AI can never do more than you could do in Discord yourself.
- **Risky changes wait for you:** deleting, banning or giving powerful permissions needs your approval on a web page. The AI cannot approve.
- **Owners stay in control:** they decide who else may use it, and can pause or remove access at any time.
- **AI apps do not see messages.** The tool for it is switched off for the whole service. The only messages Guildwright reads are those of tickets, if you turn on [transcripts](#ticket-transcripts).
- **Small:** about 33 MB of memory for 2,000 servers.

## How it works

1. You add the bot to your server, and Guildwright's address to your AI app.
2. You sign in with Discord and pick which servers the app may use, and for what.
3. You ask for what you want. The AI shows a preview of larger changes before it runs them.
4. Anything risky gives you a link, where you see each change and approve it.

You run Guildwright yourself, with your own Discord application. It is a young project that has not had an independent security review, so try it on a test server first. How it is built and protected: [docs/DESIGN.md](docs/DESIGN.md). To put it on a server: [deploy/README.md](deploy/README.md).

## Set up on your computer

You need [Rust](https://rustup.rs) 1.89 or newer and a C compiler.

### 1. Create the Discord application

In the [Discord Developer Portal](https://discord.com/developers/applications), create an application, then:

1. **General Information:** note the Application ID and Public Key.
2. **OAuth2:** note the Client Secret. Add the redirect `http://localhost:8080/oauth/discord/callback`.
3. **Bot:** create a token. Turn off **Public Bot** while testing, so only you can add it.

No privileged intents are needed. Turning on **Server Members** under **Bot > Privileged Gateway Intents** also lets the bot list all members; searching by name works without it. **Message Content** is only for [ticket transcripts](#ticket-transcripts).

### 2. Configure and start

Copy `.env.example` to `.env` and fill in the four Discord values. Git ignores `.env`; never share or commit it.

```sh
cargo run --release
```

The log prints an `install` link. Open it and add the bot to a test server that you own. Then drag the bot's role above the roles it should manage.

### 3. Connect an AI

**Claude Code** can use the local address directly. Add it, then run `/mcp` in Claude Code and sign in:

```sh
claude mcp add --transport http guildwright http://localhost:8080/mcp
```

**Claude Desktop and claude.ai** connect from Anthropic's servers, so they need a public HTTPS address:

1. Set `PUBLIC_URL` to that address and restart.
2. Add `<PUBLIC_URL>/oauth/discord/callback` as a redirect in the Developer Portal.
3. In Claude, add a custom connector with the address `<PUBLIC_URL>/mcp`.

### 4. Turn on slash commands

These also need the public address. While the service is running, set **Interactions Endpoint URL** under General Information to `<PUBLIC_URL>/discord/interactions`. Discord checks the address when you save.

## Slash commands

| Command | Who | Effect |
|---|---|---|
| `/mcp status` | Owner, administrators | Is AI access active, and the address to connect |
| `/mcp grant user level [days]` | Owner | Let a member connect: viewer, builder, moderator or full |
| `/mcp revoke user` | Owner | Remove that access at once |
| `/mcp access` | Owner, administrators | Who has access, and which apps are connected |
| `/mcp log` | Owner, administrators | The latest AI changes |
| `/mcp pause` / `/mcp resume` | Administrators may pause; only the owner resumes | Stop all AI access to the server |
| `/mcp interfaces allow` | Administrators may turn off; only the owner turns on | Whether members can use [buttons and menus](#interfaces-for-members) |
| `/mcp confirm` | Owner | After an ownership change, keep the access given earlier |
| `/mcp disconnect` | Everyone | Disconnect all AI apps from your own account |
| `/mcp forget` | Owner | Delete everything stored about the server |
| `/invite` | Everyone, also in a private chat with the bot | Get the link to add the bot to a server. While **Public Bot** is off, it only works for you |
| `/panel` | Everyone, also in a private chat with the bot | Get a button that opens [the panel](#the-panel) |

Access never adds to what a member may do in Discord; it can only be narrower.

## The panel

`<PUBLIC_URL>/panel` is a web page where people sign in with Discord. The style, fonts and pictures of all pages are in `src/web` and built into the program. Changes apply at once, without reconnecting the AI app.

| Tab | What it is for |
|---|---|
| **Reviews** | Risky changes that wait for your approval, and your last 20 decisions |
| **Connections** | Your AI apps: name them, choose their servers and permissions, disconnect them |
| **Servers** | Servers that you own, or whose owner gave you access |

A server's owner can open it there:

- **Access:** find people by name or role, pick one or more, then tick what they may do (change the server, moderate members, post messages) and until when.
- **Connected apps** and **History:** who uses AI there, and what changed.
- **Settings:** pause AI access, or delete everything stored about the server.

The member list and the role filter need the **Server Members Intent**: switch it on in the Discord Developer Portal, under Bot. Without it, people can still be found by the start of their name or by user ID. The list is only kept in memory, for two minutes. Changing the switch needs no restart, but can take two minutes to show.

Every change first asks Discord who owns the server. AI apps cannot use the panel with their connection: it needs a browser that is signed in. An AI that controls your signed-in browser could use it, as it could any other website. A sign-in ends after 30 minutes.

After *adding a permission*, some AI apps only show the new tools in a new chat.

## Interfaces for members

An interface is a message with buttons and menus that members use themselves. Just describe it to the AI, for example:

> Post "Choose your roles" in #get-roles. One button each for Minecraft, Hytale and Java updates, a menu for one colour role, and a Help button that explains how to open a ticket.

- **Roles:** a button gives a role, takes it, or both in turn. A menu lets members have one of its roles, or several. Either can be limited to members with a certain role.
- **Private answers:** buttons and menus that reply only to the person who used them.
- **Forms:** a button opens a pop-up with up to five questions, and the answers are posted in a channel you choose. Staff can get **Accept** and **Decline** buttons there, and accepting can give roles.
- **Tickets:** a button opens a private thread for the member and your staff, if you like with questions first. Both can close it. Staff can **claim** it, so that everyone sees who helps, and **delete** it for good after a confirmation.
- **Transcripts:** if you want, a copy of the conversation is saved as a file in a staff channel when a ticket is closed or deleted. See [below](#ticket-transcripts).
- **Changing it:** ask the AI. The same message is updated.

> Add an "Apply as tester" button that asks for their experience and which plugin they use. Post the answers in #staff-chat, let Staff Team decide, and give accepted people the Tester role. Also a "Get help" button that opens a ticket with Staff Team.

Guildwright sends no direct messages. To see a decision, members use the same button again. They can have one open request or ticket per button.

What keeps it safe:

- Members can never give themselves a role with powerful permissions, in the server or in one channel. This is checked again on every click, so a button stops working if its role becomes powerful later.
- Accepting a form cannot give such a role either, and nobody decides about their own request, except administrators.
- You approve every interface that changes roles, and every later change to what it does with them or who decides.
- Only staff can claim or delete tickets, and nobody but administrators their own. Discord's audit log shows who deleted one.
- Clicks only do what is stored for that button. No AI is involved, and clicks are not stored. Answers to forms are only in Discord; Guildwright just remembers who asked and how it ended.
- `/mcp pause` stops the AI but leaves buttons working. `/mcp interfaces` turns the buttons off.

The Guildwright role must be above the roles it hands out, in **Server Settings > Roles**. Buttons under a custom name and picture need a webhook that Guildwright created.

For tickets, staff and members must be able to see the channel, and members need **Send Messages in Threads** there. Discord adds a role to a ticket only if it has fewer than 100 members. Anyone with **Manage Threads** sees all tickets.

### Ticket transcripts

Off unless you ask for them, for example: "Save transcripts of tickets in #ticket-log." You approve this, because it copies private conversations.

- They need the **Message Content** intent: Discord Developer Portal, your application, **Bot**. If it is off, Guildwright refuses to set them up and says why.
- The channel must not be visible to everyone. The approval page lists the roles that can read it.
- Each ticket tells its members that a copy will be saved.
- The file is a web page with names, times, texts and embeds. Pictures and files are only listed by name.
- Guildwright reads the messages once, keeps no copy and does not send them to an AI app.
- If the copy fails, an open ticket is not deleted, and closing one says so in the ticket.

## Message reading is off

Apart from ticket transcripts, Guildwright does not read what members write, and AI apps never see it. The tool for it exists but is hidden, cannot be allowed when connecting, and has no slash command.

Setting `ALLOW_MESSAGE_READING=true` offers it to every server. Each owner then still has to run `/mcp messages`, and each user has to tick it when connecting. It also needs the **Message Content** intent. Ask Discord support first, because it sends members' messages to an AI service.

## Test

No Discord account is needed. The second line needs [Node.js](https://nodejs.org) 22 or newer; on Windows the program is `guildwright.exe`.

```sh
cargo test
cargo build && node tests/run.mjs target/debug/guildwright
```

It runs the real program against a fake Discord, which checks every request against Discord's own API description (`tests/discord-openapi.json`). The test files run at the same time:

| File | Covers |
|---|---|
| `login.test.mjs` | Login, tokens, scopes, Gateway, public pages |
| `tools.test.mjs` | Every tool, and a whole server layout in one plan |
| `security.test.mjs` | Other servers, gaining power, private channels, approval, losing access, secrets |
| `interfaces.test.mjs` | Buttons and menus: building, clicking, gaining power, forged clicks, switching off |
| `panel.test.mjs` | The panel: signing in, access, connections, forged requests |
| `requests.test.mjs` | Forms, decisions and tickets: asking, deciding, closing, and who may not |
| `restart.test.mjs` | Crashes in the middle of a plan, and restoring a backup |

Add a name, such as `login`, to run one file. With `SHOW_MEMORY=1` and `GUILDS=2000`, `login` also measures memory (Windows).

## Code

| File | Purpose |
|---|---|
| `src/oauth.rs`, `src/pages.rs` | Login for MCP clients, and the pages users see |
| `src/discord.rs`, `src/model.rs` | The access check that every tool goes through, and Discord's permission rules |
| `src/plan.rs`, `src/approve.rs` | Preview, approval, running and restarting plans |
| `src/tools/` | The tools |
| `src/rest.rs` | Requests to Discord: fair sharing, rate limits, stopping servers that keep failing |
| `src/interactions.rs` | Slash commands |
| `src/interfaces.rs` | What happens when a member uses a button or menu |
| `src/requests.rs` | Forms, staff decisions and tickets |
| `src/gateway.rs`, `src/cache.rs` | Shards and the compact cache |
| `src/db.rs` | Storage; tokens are only kept as hashes |
| `src/panel.rs`, `src/web.rs`, `src/web/` | The panel, and the style and scripts of all pages |

## Contributing and security

See [CONTRIBUTING.md](CONTRIBUTING.md). Please report security problems privately, as described in [SECURITY.md](SECURITY.md).

## License

[MIT](LICENSE). The fonts in `src/web` have their own license, the [SIL Open Font License](src/web/OFL.txt). `tests/discord-openapi.json` is an excerpt of [Discord's API description](https://github.com/discord/discord-api-spec), also under MIT.

Guildwright is not made or endorsed by Discord or Anthropic.
