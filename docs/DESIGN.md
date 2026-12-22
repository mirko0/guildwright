# How Guildwright is designed

Guildwright is a hosted service that lets a user connect Claude (or another MCP client) and have it configure Discord servers they are allowed to manage.

Written on 2026-12-22. Facts about Discord and MCP come from the sources at the end.

## Decisions

| Question | Decision |
|---|---|
| Language | Rust |
| Discord library | Twilight 0.18: HTTP, Gateway and a deliberately small cache |
| Sharding | Included from the start, so the bot is online and can gain live features |
| Use | One service for many servers; users add it to their AI app by address |
| MCP | Official Rust SDK (`rmcp` 3.x), remote Streamable HTTP, stateless |
| Login | Our own OAuth server for MCP clients, with Discord as the identity provider |
| Who gets access | The server owner by default; others only through an owner's `/mcp grant` |
| What access means | A grant can only narrow a user's own Discord permissions, never widen them |
| Dangerous actions | Need approval by the human on our web page, not just by the AI |

## Language and library

### Gateway and sharding

The bot keeps a Gateway connection so it appears online and can gain live features later.

- **Shard count:** ask Discord (`GET /gateway/bot`) and use its recommendation. Sharding is mandatory at 2,500 servers, so we start with one shard and grow without code changes.
- **Start-up:** respect `max_concurrency` and the limit of 1,000 new sessions a day. Start a new session after a deploy, because a resumed one does not list the servers again. Resume after short connection problems.
- **Memory:** subscribe to the `GUILDS` intent only at first. Cache servers, channels and roles; do not cache members, presences or messages.
- **Separation:** one program with two roles, `web` (MCP, login, approvals) and `gateway` (shards). They run together at first and separately later, each gateway process owning a range of shards.
- **Slash commands stay on HTTP.** Discord allows either HTTP or Gateway delivery, not both. With HTTP, `/mcp pause` still works if a shard is down.

### Sharding and the 50 requests per second

Sharding does **not** raise this limit. Shards split incoming events; the limit counts outgoing REST requests for the whole bot, whatever the number of shards or servers.

The Gateway does help indirectly: channel and role changes are pushed to us, so most configuration reads come from the cache instead of using up requests. Security checks before a write still go to Discord live.

As a rough guide, a setup with 100 changes uses 2 seconds of the global budget, so 50 per second is about 30 such setups a minute. Per-route limits will usually slow a single server first.

Discord's support article offers higher limits to bots in 150,000 or more servers. Its rate-limit page also says to contact support if normal operation repeatedly triggers bans. Do not spread servers over several bots to dodge the limit: the Developer Policy forbids circumventing it.

### Architecture

One Rust binary (`axum` + `tokio`) behind HTTPS:

```
Claude ──HTTPS──> /mcp                    MCP tools
Browser ────────> /oauth/*, /approve/*, /panel    login, consent, approvals, panel
Discord ────────> /discord/interactions   slash commands (signature checked)
Discord <──WebSocket──> gateway shards    online status, live events, small cache
                     │
              policy check ──> per-server queue ──> Discord REST
                     │
                  database: grants, tokens (hashed), plans, audit log
```

Start with SQLite on one instance. Move to Postgres, plus a shared rate limiter, when a second instance is needed.

Claude reaches connectors from Anthropic's cloud, even in Claude Desktop. The service therefore needs a public HTTPS address with an IPv4 record.

## Security

### Two separate logins

The Discord token and the MCP token must never be the same thing. The MCP specification forbids accepting or forwarding tokens issued for another service.

1. The user adds our URL in Claude. We answer `401` with a pointer to our metadata.
2. Claude registers as a client and opens our authorization page with PKCE.
3. **Our consent page** shows the client's name, redirect address and requested scopes.
4. The user signs in with Discord (`identify` and `guilds` scopes). We read their ID and server list, then discard the Discord token.
5. The user picks which servers this connection may touch.
6. We issue our own token, valid only for our MCP address.

Step 3 is essential. All users share our one Discord client ID, so without per-client consent an attacker's client could ride on an earlier Discord approval (the "confused deputy" attack).

Requirements:

- PKCE S256, exact redirect matching, and single-use `state` that expires within 10 minutes.
- Protected Resource Metadata (RFC 9728), authorization server metadata, `iss` in responses, and audience checks.
- Client ID Metadata Documents first. Also support Dynamic Client Registration: MCP has deprecated it, but some clients still need it.
- Fetching client metadata documents must block private addresses, redirects and large bodies (SSRF).
- Opaque access tokens lasting 15 minutes; rotating refresh tokens; only hashes stored.
- Callback for Claude web and Desktop: `https://claude.ai/api/mcp/auth_callback`. Claude Code uses a localhost callback on a varying port.

### Proving a user may manage a server

Never trust a `guild_id` from a URL, an install redirect or the AI. For each call, check with the **bot token**:

1. Is the bot still in the server?
2. Is the user the current `owner_id`? If not, is there an active grant **and** are they still a member?
3. Was this server selected for this connection, and does the token have the scope?
4. Does the user hold the Discord permission this action needs, in that channel?
5. Is the target role or member below the **user's** highest role (unless they are the owner), and below the bot's?
6. When granting permissions, does the user already hold every permission being granted?

7. If the server requires two-factor authentication for moderation, did the user have it when they last signed in?

Checks 4 to 6 matter most. Discord only checks what the *bot* may do, so without them a junior moderator could use our powerful bot to promote themselves.

Writes always check live. Reads may use data up to 30 seconds old.

### Owner commands

| Command | Effect |
|---|---|
| `/mcp grant user level [days]` | Allow a member at a level |
| `/mcp revoke user` | Remove access immediately |
| `/mcp access` | Show grants and connected clients |
| `/mcp pause` / `/mcp resume` | Stop all AI access to this server |
| `/mcp log` | Show recent AI actions |
| `/mcp confirm` | Keep existing grants after an ownership change |
| `/mcp disconnect` | Anyone: disconnect their own AI apps |
| `/mcp forget` | Delete everything stored about the server |

- The panel at `/panel` does the same in a browser, with a tab for reviews, connections and servers. Owners pick people by name or role there, and can allow each kind of change separately, such as only posting messages. Everyone can change what their own apps may do. Every change there asks Discord for the current owner first.
- Only the current owner can grant. The handler checks this itself, because Discord's command visibility settings are not a security boundary.
- Anyone with Administrator may `pause`; only the owner may `resume`.
- If ownership changes, every grant is suspended until the new owner confirms.
- Grants go to users, not roles, in version 1. Role grants would let anyone who can assign the role hand out access.

| Level | Allows |
|---|---|
| `viewer` | Read configuration |
| `builder` | Channels, roles, settings, community features |
| `moderator` | Member actions and moderation |
| `full` | All enabled tools |

Reading messages is switched off for the whole service. If it is ever offered, it is a separate opt-in at every level.

### AI-specific risks

Channel topics, usernames and messages can contain text meant to manipulate the AI. Claude can also simply make a mistake. So:

- **Preview, then apply.** Bulk changes produce a stored plan showing the exact differences. The plan is tied to the user and server, expires in 30 minutes and works once. If the server changed meanwhile, it is rejected. A plan stops at the first failure, except for the order of roles: nothing depends on it, so it is reported and the plan goes on.
- **Human approval.** The user opens a link and confirms while signed in with the same Discord account. It is required for deleting channels or roles, bans, kicks, prunes, granting powerful permissions, changing `@everyone`, and large batches.
- Never create roles with Administrator, or grant it.
- Never return webhook tokens or other secrets to the AI.
- Block `@everyone`, `@here` and role mentions by default when sending messages.
- Mark all text from Discord as untrusted in results.
- Record every action in our log and in Discord's audit log reason, with the requesting user's ID.
- Save a configuration snapshot before each plan. It can recreate settings, but **deleted messages are gone and recreated channels get new IDs**.

### Bot permissions

The install link uses the standard set. Administrator is not offered:

| Install | Permission value | Trade-off |
|---|---|---|
| **Standard** | `8866461766385655` | Everything documented except Administrator. Private channels may be hidden from it. |
| Full | `8` | Administrator. Sees everything, but a leaked bot token does far more damage. |

Standard is broad because a bot can only grant permissions it holds itself. Since 2026-11-16 Discord leaves out channels the bot cannot view, so the overview must warn that hidden channels may exist.

The bot token is the most valuable secret, since it reaches every server it is in. Keep it in a secret store, out of logs, with a rehearsed rotation procedure.

## Discord functions and MCP tools

All tools, including what is left out and why: [TOOLS.md](TOOLS.md).

All 67 tools are built. The full audit covers all 250 operations in Discord's official specification: [DISCORD_API_AUDIT.md](DISCORD_API_AUDIT.md).

| Tool group | Tools | Operations covered |
|---|---|---|
| 1. Core setup | Overview, channels, roles, permissions, server settings, members, audit log, bot profile, voice regions | 35 |
| 2. Community | Onboarding, welcome screen, AutoMod, emoji, stickers, sounds, events, invites, webhooks, templates, command permissions | 74 |
| 3. Moderation | Ban, unban, kick, prune, join requests, incident actions, voice state | 12 |
| 4. Messages | Send, edit, delete, pin, threads, reactions, webhook messages, built-in stickers and sounds, opt-in reading | 38 |
| Later | Play soundboard sounds (needs a voice connection) | 1 |
| Internal or not exposed | Login, slash commands, games SDK, monetisation | 90 |

Four tools have no single Discord equivalent:

- `list_servers`: servers this connection may manage
- `preview_changes`: validate a set of typed changes and return the differences
- `apply_changes`: run an approved plan
- `get_job`: progress of a long-running plan

### Tool rules

- Tools are typed. There is no "call any Discord endpoint" tool: it would bypass our policy, and Claude's review criteria advise against it.
- Reads, writes and deletes are separate tools, each with a title and the correct read-only or destructive hint.
- Only list the tools the token's scopes allow, which also keeps the AI's context small.
- Permissions are names such as `MANAGE_CHANNELS`, never raw numbers.
- Errors say how to fix the problem, for example "Move the bot's role above Moderator".
- Results are paginated and stay well below Claude's limits: about 150,000 characters on web and Desktop, 25,000 tokens by default in Claude Code.
- Claude's tool calls time out after 240 seconds, so large plans run as jobs.

### Rate limits

- Follow Discord's response headers; do not hard-code route limits.
- Queue per server with fair sharing, so one server cannot use up the global 50 per second.
- Discord temporarily blocks an IP after 10,000 invalid responses (401, 403, 429) in 10 minutes. This would affect every server, so check permissions before calling and suspend servers that keep failing.

### What the AI cannot do

- **Create a server.** Discord removed this for bots in July 2025. The user creates an empty one and installs the bot.
- Move the bot's own role above its current position. The owner must drag it up once.
- Manage the owner, or roles and members above the bot.

## Sources

- Discord: [OAuth2](https://docs.discord.com/developers/topics/oauth2), [permissions](https://docs.discord.com/developers/topics/permissions), [rate limits](https://docs.discord.com/developers/topics/rate-limits), [Gateway](https://docs.discord.com/developers/events/gateway), [interactions](https://docs.discord.com/developers/interactions/overview), [guilds](https://docs.discord.com/developers/resources/guild), [change log](https://docs.discord.com/developers/change-log), [Developer Policy](https://docs.discord.com/developers/policies/developer-policy), [Developer Terms](https://docs.discord.com/developers/policies/developer-terms-of-service), [rate limit support article](https://support-dev.discord.com/hc/en-us/articles/6223003921559-My-Bot-is-Being-Rate-Limited), [API spec](https://github.com/discord/discord-api-spec)
- MCP: [authorization](https://modelcontextprotocol.io/specification/2026-07-28/basic/authorization), [security practices](https://modelcontextprotocol.io/docs/tutorials/security/security_best_practices), [Streamable HTTP](https://modelcontextprotocol.io/specification/2026-07-28/basic/transports/streamable-http)
- Claude: [building connectors](https://claude.com/docs/connectors/building), [authentication](https://claude.com/docs/connectors/building/authentication), [review criteria](https://claude.com/docs/connectors/building/review-criteria)
- Libraries: [Twilight](https://github.com/twilight-rs/twilight), [Serenity](https://github.com/serenity-rs/serenity), [DisGo](https://github.com/disgoorg/disgo), [JDA](https://github.com/discord-jda/JDA), [Rust MCP SDK](https://github.com/modelcontextprotocol/rust-sdk)
