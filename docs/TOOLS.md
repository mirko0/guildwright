# Tools

Endpoint-level detail is in [DISCORD_API_AUDIT.md](DISCORD_API_AUDIT.md).

66 tools are offered; one more, `read_messages`, is switched off. **Approval** means the user must confirm on our web page before it runs. Any plan with more than 30 steps needs it too.

## Exposed tools

### Service tools

| Tool | Does |
|---|---|
| `list_servers` | Lists servers this connection may manage |
| `preview_changes` | Checks a set of changes and shows the differences |
| `apply_changes` | Runs a previewed plan (approval if it contains risky changes) |
| `get_job` | Shows progress of a long plan |

### Core setup

| Tool | Does | Approval |
|---|---|---|
| `get_server_overview` | Settings, channels, roles, member counts per role | |
| `get_channel` | One channel and its permission overrides | |
| `check_permissions` | What a member or role can do, server-wide or in a channel | |
| `find_members` | Search or list members | |
| `get_audit_log` | Discord's audit log | |
| `get_snapshot` | Saved states from before earlier changes, kept 30 days | |
| `update_server_settings` | Name, icon, banner, verification level, system and rules channels, AFK | For lower verification or content filter |
| `create_channels` | Text, voice, forum, announcement, stage, categories | |
| `update_channels` | Rename, move, topic, slowmode, forum tags, voice settings and status | When copying a category's permissions |
| `delete_channels` | Delete channels | Yes |
| `set_channel_permissions` | Set or remove role and member overrides | For `@everyone` or powerful permissions |
| `create_roles` | Name, colour, icon, permissions | For powerful permissions |
| `update_roles` | Edit and reorder roles. Roles that the bot cannot move are left out and reported | For `@everyone` or powerful permissions |
| `delete_roles` | Delete roles | Yes |
| `update_bot_profile` | The bot's nickname and look in one server | |
| `list_voice_regions` | Valid regions for voice channels | |
| `update_member` | Nickname, roles, timeout, voice mute, deafen and move | For powerful roles |

### Community and integrations

| Tool | Does | Approval |
|---|---|---|
| `get_community_settings` | Onboarding, welcome screen, widget, vanity URL, templates | |
| `update_community_settings` | Edit onboarding, welcome screen, widget | |
| `save_server_template` / `delete_server_template` | Manage server templates | Yes: anyone with the link can see the layout |
| `list_automod_rules` / `save_automod_rule` / `delete_automod_rule` | Manage AutoMod | Deleting, switching off or weakening |
| `list_expressions` / `save_expression` / `delete_expression` | Emoji, stickers, soundboard sounds | Delete only |
| `list_events` / `save_event` / `delete_event` | Scheduled events | Deleting, ending or cancelling |
| `set_stage` | Open, change or close a stage | When notifying everyone |
| `list_access_points` | Invites, webhooks, integrations, command permissions; secrets removed | |
| `save_invite` / `revoke_invite` | Manage invites | |
| `save_webhook` / `delete_webhook` | Manage webhooks and followed channels | Delete only |
| `set_command_permissions` | Who may use which of our bot's slash commands; needs testing with a bot token | Yes |
| `remove_integration` | Remove an integration, including another bot | Yes |

### Moderation

| Tool | Does | Approval |
|---|---|---|
| `get_moderation_state` | Bans, join requests, prune preview | |
| `get_voice_state` | Whether a member is in voice, and where | |
| `kick_members` | Kick | Yes |
| `ban_members` | Ban one or many | Yes |
| `unban_member` | Remove a ban | |
| `prune_members` | Remove inactive members | Yes |
| `review_join_request` | Accept or reject applications | |
| `set_incident_actions` | Temporarily pause invites or DMs during a raid | |

### Messages and threads

| Tool | Does | Approval |
|---|---|---|
| `send_message` / `edit_message` | Post rules, announcements, embeds, polls; edit and publish the bot's messages | For publishing and for pinging `@everyone` |
| `set_message_pin` | Pin or unpin | |
| `delete_messages` | Delete messages or reactions | Yes, in bulk |
| `list_threads` / `save_thread` | List and create threads, manage their members | |
| `add_reaction` / `remove_reaction` | The bot's own reactions | |
| `send_webhook_message` | Post or edit under a custom name and avatar; the secret stays with us | Yes |
| `join_thread` / `leave_thread` | The bot joins or leaves a thread | |
| `list_default_stickers_and_sounds` | Discord's built-in stickers and sounds | |
| `read_messages` | Read and search messages, pins, reactions, poll votes | **Switched off** for the whole service, see [README](../README.md#message-reading-is-off) |

### Interfaces for members

| Tool | Does | Approval |
|---|---|---|
| `list_interfaces` | Lists messages with buttons and menus and their problems, or shows one completely | |
| `save_interface` | Post or change one: buttons and menus that give or take roles, answer privately, ask questions in a form, open a ticket or open links | When it or a staff decision changes roles, it saves ticket transcripts, or it uses a webhook's name |
| `delete_interface` | Delete one; members keep their roles | |

### Live features

| Tool | Does | Approval |
|---|---|---|
| `play_soundboard_sound` | Joins a voice channel, plays a sound and leaves | |

"Powerful" also covers roles that get moderation rights, or access to a private channel, from channel settings.

Other limits:

- An interface never gives a role with powerful permissions, not even with approval. This is checked on every click too. A server can have 100 interfaces, and a member can click 10 times at once, then once every 2 seconds. A member can send 5 forms or tickets at once, then one every 2 minutes.
- Staff roles of a ticket can claim, close and permanently delete it, even without Manage Threads. The preview says so.
- Transcripts of tickets need the Message Content intent and a channel that not everyone can see. Turning them on, or changing where they go, needs approval. A file holds up to 5,000 messages or 8 MB.
- Messages that the bot posted for someone else can only be edited by members with Manage Messages.
- One plan holds up to 250 steps and 500 entries. Each user can make 300 calls at once, then 2 per second, and 2,000 changes or plans a day.

## Not exposed

| Function | Why |
|---|---|
| Send a direct message | Discord forbids contacting users without their permission |
| Add a member to a server | Needs that person's own Discord login |
| Webhook addresses and tokens | Anyone holding one can post to the channel |
| Change the bot's global name, avatar or application settings | Would affect every server |
| App-wide emoji | Shared by every server |
| Create or edit the bot's slash commands | Could break `/mcp` access controls |
| Make the bot leave a server | Better as an owner-only slash command |
| Linked role setup | Shared by every server |
| Lobbies, Social SDK, activities | For games, not server administration |
| Purchases and subscriptions | About the app's own billing |
| Group DMs, user connections | Act as a user, not a bot |
| Typing indicator, widget image and JSON | No practical value |
| Old pin endpoints | Replaced by newer ones, which we use |
| Discord login keys, Gateway address | Internal plumbing |

## Not possible for any bot

Creating a server is no longer available to bots. Discord's specification also has no operation to delete a server, transfer ownership, or buy boosts.
