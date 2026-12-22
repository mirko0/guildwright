# Discord API audit

Generated on 2026-12-22 from Discord's official OpenAPI preview spec (API v10): <https://github.com/discord/discord-api-spec>.
All 250 operations are listed once. For tool design and permission rules, see [DESIGN.md](DESIGN.md).

| Group | Operations |
|---|---|
| Core server setup | 35 |
| Community and integrations | 74 |
| Moderation | 12 |
| Messages and threads | 38 |
| Live features (needs a voice connection) | 1 |
| Used internally by the service | 26 |
| Not exposed | 64 |

## Core server setup

| MCP tool | Method | Endpoint |
|---|---|---|
| list_voice_regions | GET | `/guilds/{guild_id}/regions` |
| list_voice_regions | GET | `/voice/regions` |
| update_bot_profile | PATCH | `/guilds/{guild_id}/members/@me` |
| check_permissions | GET | `/channels/{channel_id}/permissions/member/{user_id}` |
| check_permissions | GET | `/channels/{channel_id}/permissions/role/{role_id}` |
| check_permissions | GET | `/guilds/{guild_id}/permissions/member/{user_id}` |
| check_permissions | GET | `/guilds/{guild_id}/permissions/role/{role_id}` |
| get_server_overview | GET | `/guilds/{guild_id}` |
| get_server_overview | GET | `/guilds/{guild_id}/channels` |
| get_server_overview | GET | `/guilds/{guild_id}/preview` |
| get_server_overview | GET | `/guilds/{guild_id}/roles` |
| get_server_overview | GET | `/guilds/{guild_id}/roles/member-counts` |
| get_server_overview | GET | `/guilds/{guild_id}/roles/{role_id}` |
| update_server_settings | PATCH | `/guilds/{guild_id}` |
| get_channel | GET | `/channels/{channel_id}` |
| create_channels | POST | `/guilds/{guild_id}/channels` |
| update_channels | PATCH | `/channels/{channel_id}` |
| update_channels | PUT | `/channels/{channel_id}/voice-status` |
| update_channels | PATCH | `/guilds/{guild_id}/channels` |
| delete_channels | DELETE | `/channels/{channel_id}` |
| set_channel_permissions | PUT | `/channels/{channel_id}/permissions/{overwrite_id}` |
| set_channel_permissions | DELETE | `/channels/{channel_id}/permissions/{overwrite_id}` |
| create_roles | POST | `/guilds/{guild_id}/roles` |
| update_roles | PATCH | `/guilds/{guild_id}/roles` |
| update_roles | PATCH | `/guilds/{guild_id}/roles/{role_id}` |
| delete_roles | DELETE | `/guilds/{guild_id}/roles/{role_id}` |
| get_audit_log | GET | `/guilds/{guild_id}/audit-logs` |
| find_members | GET | `/guilds/{guild_id}/members` |
| find_members | GET | `/guilds/{guild_id}/members/search` |
| find_members | GET | `/guilds/{guild_id}/members/{user_id}` |
| find_members | GET | `/users/{user_id}` |
| update_member | PATCH | `/guilds/{guild_id}/members/{user_id}` |
| update_member | PUT | `/guilds/{guild_id}/members/{user_id}/roles/{role_id}` |
| update_member | DELETE | `/guilds/{guild_id}/members/{user_id}/roles/{role_id}` |
| update_member | PATCH | `/guilds/{guild_id}/voice-states/{user_id}` |

## Community and integrations

| MCP tool | Method | Endpoint |
|---|---|---|
| set_command_permissions | PUT | `/applications/{application_id}/guilds/{guild_id}/commands/{command_id}/permissions` |
| get_community_settings | GET | `/guilds/templates/{code}` |
| get_community_settings | GET | `/guilds/{guild_id}/new-member-welcome` |
| get_community_settings | GET | `/guilds/{guild_id}/onboarding` |
| get_community_settings | GET | `/guilds/{guild_id}/templates` |
| get_community_settings | GET | `/guilds/{guild_id}/vanity-url` |
| get_community_settings | GET | `/guilds/{guild_id}/welcome-screen` |
| get_community_settings | GET | `/guilds/{guild_id}/widget` |
| update_community_settings | PUT | `/guilds/{guild_id}/onboarding` |
| update_community_settings | PATCH | `/guilds/{guild_id}/welcome-screen` |
| update_community_settings | PATCH | `/guilds/{guild_id}/widget` |
| save_server_template | POST | `/guilds/{guild_id}/templates` |
| save_server_template | PUT | `/guilds/{guild_id}/templates/{code}` |
| save_server_template | PATCH | `/guilds/{guild_id}/templates/{code}` |
| delete_server_template | DELETE | `/guilds/{guild_id}/templates/{code}` |
| list_automod_rules | GET | `/guilds/{guild_id}/auto-moderation/rules` |
| list_automod_rules | GET | `/guilds/{guild_id}/auto-moderation/rules/{rule_id}` |
| save_automod_rule | POST | `/guilds/{guild_id}/auto-moderation/rules` |
| save_automod_rule | PATCH | `/guilds/{guild_id}/auto-moderation/rules/{rule_id}` |
| delete_automod_rule | DELETE | `/guilds/{guild_id}/auto-moderation/rules/{rule_id}` |
| list_expressions | GET | `/guilds/{guild_id}/emojis` |
| list_expressions | GET | `/guilds/{guild_id}/emojis/{emoji_id}` |
| list_expressions | GET | `/guilds/{guild_id}/soundboard-sounds` |
| list_expressions | GET | `/guilds/{guild_id}/soundboard-sounds/{sound_id}` |
| list_expressions | GET | `/guilds/{guild_id}/stickers` |
| list_expressions | GET | `/guilds/{guild_id}/stickers/{sticker_id}` |
| list_expressions | GET | `/stickers/{sticker_id}` |
| save_expression | POST | `/guilds/{guild_id}/emojis` |
| save_expression | PATCH | `/guilds/{guild_id}/emojis/{emoji_id}` |
| save_expression | POST | `/guilds/{guild_id}/soundboard-sounds` |
| save_expression | PATCH | `/guilds/{guild_id}/soundboard-sounds/{sound_id}` |
| save_expression | POST | `/guilds/{guild_id}/stickers` |
| save_expression | PATCH | `/guilds/{guild_id}/stickers/{sticker_id}` |
| delete_expression | DELETE | `/guilds/{guild_id}/emojis/{emoji_id}` |
| delete_expression | DELETE | `/guilds/{guild_id}/soundboard-sounds/{sound_id}` |
| delete_expression | DELETE | `/guilds/{guild_id}/stickers/{sticker_id}` |
| list_events | GET | `/guilds/{guild_id}/scheduled-events` |
| list_events | GET | `/guilds/{guild_id}/scheduled-events/{guild_scheduled_event_id}` |
| list_events | GET | `/guilds/{guild_id}/scheduled-events/{guild_scheduled_event_id}/users` |
| list_events | GET | `/guilds/{guild_id}/scheduled-events/{guild_scheduled_event_id}/users/counts` |
| list_events | GET | `/guilds/{guild_id}/scheduled-events/{guild_scheduled_event_id}/{guild_scheduled_event_exception_id}/users` |
| list_events | GET | `/stage-instances/{channel_id}` |
| save_event | POST | `/guilds/{guild_id}/scheduled-events` |
| save_event | PATCH | `/guilds/{guild_id}/scheduled-events/{guild_scheduled_event_id}` |
| save_event | POST | `/guilds/{guild_id}/scheduled-events/{guild_scheduled_event_id}/exceptions` |
| save_event | PATCH | `/guilds/{guild_id}/scheduled-events/{guild_scheduled_event_id}/exceptions/{exception_id}` |
| save_event | POST | `/stage-instances` |
| save_event | PATCH | `/stage-instances/{channel_id}` |
| delete_event | DELETE | `/guilds/{guild_id}/scheduled-events/{guild_scheduled_event_id}` |
| delete_event | DELETE | `/guilds/{guild_id}/scheduled-events/{guild_scheduled_event_id}/exceptions/{exception_id}` |
| delete_event | DELETE | `/stage-instances/{channel_id}` |
| list_access_points (secrets redacted) | GET | `/applications/{application_id}/guilds/{guild_id}/commands/permissions` |
| list_access_points (secrets redacted) | GET | `/applications/{application_id}/guilds/{guild_id}/commands/{command_id}/permissions` |
| list_access_points (secrets redacted) | GET | `/channels/{channel_id}/invites` |
| list_access_points (secrets redacted) | GET | `/channels/{channel_id}/webhooks` |
| list_access_points (secrets redacted) | GET | `/guilds/{guild_id}/integrations` |
| list_access_points (secrets redacted) | GET | `/guilds/{guild_id}/invites` |
| list_access_points (secrets redacted) | GET | `/guilds/{guild_id}/webhooks` |
| list_access_points (secrets redacted) | GET | `/invites/{code}` |
| list_access_points (secrets redacted) | GET | `/invites/{code}/target-users` |
| list_access_points (secrets redacted) | GET | `/invites/{code}/target-users/job-status` |
| list_access_points (secrets redacted) | GET | `/webhooks/{webhook_id}` |
| save_invite | POST | `/channels/{channel_id}/invites` |
| save_invite | PUT | `/invites/{code}/target-users` |
| save_invite | POST | `/invites/{code}/target-users/bulk-add` |
| save_invite | POST | `/invites/{code}/target-users/bulk-delete` |
| save_invite | PUT | `/invites/{code}/target-users/{user_id}` |
| save_invite | DELETE | `/invites/{code}/target-users/{user_id}` |
| revoke_invite | DELETE | `/invites/{code}` |
| save_webhook | POST | `/channels/{channel_id}/followers` |
| save_webhook | POST | `/channels/{channel_id}/webhooks` |
| save_webhook | PATCH | `/webhooks/{webhook_id}` |
| delete_webhook | DELETE | `/webhooks/{webhook_id}` |
| remove_integration | DELETE | `/guilds/{guild_id}/integrations/{integration_id}` |

## Moderation

| MCP tool | Method | Endpoint |
|---|---|---|
| get_voice_state | GET | `/guilds/{guild_id}/voice-states/{user_id}` |
| get_moderation_state | GET | `/guilds/{guild_id}/bans` |
| get_moderation_state | GET | `/guilds/{guild_id}/bans/{user_id}` |
| get_moderation_state | GET | `/guilds/{guild_id}/prune` |
| get_moderation_state | GET | `/guilds/{guild_id}/requests` |
| ban_members | PUT | `/guilds/{guild_id}/bans/{user_id}` |
| ban_members | POST | `/guilds/{guild_id}/bulk-ban` |
| unban_member | DELETE | `/guilds/{guild_id}/bans/{user_id}` |
| kick_members | DELETE | `/guilds/{guild_id}/members/{user_id}` |
| prune_members | POST | `/guilds/{guild_id}/prune` |
| review_join_request | PATCH | `/guilds/{guild_id}/requests/{request_id}` |
| set_incident_actions | PUT | `/guilds/{guild_id}/incident-actions` |

## Messages and threads

| MCP tool | Method | Endpoint |
|---|---|---|
| list_threads | GET | `/channels/{channel_id}/thread-members` |
| list_threads | GET | `/channels/{channel_id}/thread-members/{user_id}` |
| list_threads | GET | `/channels/{channel_id}/threads/archived/private` |
| list_threads | GET | `/channels/{channel_id}/threads/archived/public` |
| list_threads | GET | `/channels/{channel_id}/threads/search` |
| list_threads | GET | `/guilds/{guild_id}/threads/active` |
| add_reaction | PUT | `/channels/{channel_id}/messages/{message_id}/reactions/{emoji_name}/@me` |
| remove_reaction | DELETE | `/channels/{channel_id}/messages/{message_id}/reactions/{emoji_name}/@me` |
| send_webhook_message | POST | `/webhooks/{webhook_id}/{webhook_token}` |
| send_webhook_message | GET | `/webhooks/{webhook_id}/{webhook_token}/messages/{message_id}` |
| send_webhook_message | PATCH | `/webhooks/{webhook_id}/{webhook_token}/messages/{message_id}` |
| send_webhook_message | DELETE | `/webhooks/{webhook_id}/{webhook_token}/messages/{message_id}` |
| join_thread | PUT | `/channels/{channel_id}/thread-members/@me` |
| leave_thread | DELETE | `/channels/{channel_id}/thread-members/@me` |
| list_default_stickers_and_sounds | GET | `/soundboard-default-sounds` |
| list_default_stickers_and_sounds | GET | `/sticker-packs` |
| list_default_stickers_and_sounds | GET | `/sticker-packs/{pack_id}` |
| save_thread | POST | `/channels/{channel_id}/messages/{message_id}/threads` |
| save_thread | PUT | `/channels/{channel_id}/thread-members/{user_id}` |
| save_thread | DELETE | `/channels/{channel_id}/thread-members/{user_id}` |
| save_thread | POST | `/channels/{channel_id}/threads` |
| delete_messages | POST | `/channels/{channel_id}/messages/bulk-delete` |
| delete_messages | DELETE | `/channels/{channel_id}/messages/{message_id}` |
| delete_messages | DELETE | `/channels/{channel_id}/messages/{message_id}/reactions` |
| delete_messages | DELETE | `/channels/{channel_id}/messages/{message_id}/reactions/{emoji_name}` |
| delete_messages | DELETE | `/channels/{channel_id}/messages/{message_id}/reactions/{emoji_name}/{user_id}` |
| read_messages (switched off) | GET | `/channels/{channel_id}/messages` |
| read_messages (switched off) | GET | `/channels/{channel_id}/messages/pins` |
| read_messages (switched off) | GET | `/channels/{channel_id}/messages/{message_id}` |
| read_messages (switched off) | GET | `/channels/{channel_id}/messages/{message_id}/reactions/{emoji_name}` |
| read_messages (switched off) | GET | `/channels/{channel_id}/polls/{message_id}/answers/{answer_id}` |
| read_messages (switched off) | GET | `/guilds/{guild_id}/messages/search` |
| send_message / edit_message | POST | `/channels/{channel_id}/messages` |
| send_message / edit_message | PATCH | `/channels/{channel_id}/messages/{message_id}` |
| send_message / edit_message | POST | `/channels/{channel_id}/messages/{message_id}/crosspost` |
| send_message / edit_message | POST | `/channels/{channel_id}/polls/{message_id}/expire` |
| set_message_pin | PUT | `/channels/{channel_id}/messages/pins/{message_id}` |
| set_message_pin | DELETE | `/channels/{channel_id}/messages/pins/{message_id}` |

## Live features (needs a voice connection)

| MCP tool | Method | Endpoint |
|---|---|---|
| play_soundboard_sound | POST | `/channels/{channel_id}/send-soundboard-sound` |

## Used internally by the service

| Reason | Method | Endpoint |
|---|---|---|
| Gateway start-up and shard count | GET | `/gateway/bot` |
| Service internals (login, slash commands, install state) | GET | `/applications/@me` |
| Service internals (login, slash commands, install state) | PATCH | `/applications/@me` |
| Service internals (login, slash commands, install state) | GET | `/applications/{application_id}` |
| Service internals (login, slash commands, install state) | PATCH | `/applications/{application_id}` |
| Service internals (login, slash commands, install state) | GET | `/applications/{application_id}/commands` |
| Service internals (login, slash commands, install state) | POST | `/applications/{application_id}/commands` |
| Service internals (login, slash commands, install state) | PUT | `/applications/{application_id}/commands` |
| Service internals (login, slash commands, install state) | GET | `/applications/{application_id}/commands/{command_id}` |
| Service internals (login, slash commands, install state) | PATCH | `/applications/{application_id}/commands/{command_id}` |
| Service internals (login, slash commands, install state) | DELETE | `/applications/{application_id}/commands/{command_id}` |
| Service internals (login, slash commands, install state) | GET | `/applications/{application_id}/guilds/{guild_id}/commands` |
| Service internals (login, slash commands, install state) | POST | `/applications/{application_id}/guilds/{guild_id}/commands` |
| Service internals (login, slash commands, install state) | PUT | `/applications/{application_id}/guilds/{guild_id}/commands` |
| Service internals (login, slash commands, install state) | GET | `/applications/{application_id}/guilds/{guild_id}/commands/{command_id}` |
| Service internals (login, slash commands, install state) | PATCH | `/applications/{application_id}/guilds/{guild_id}/commands/{command_id}` |
| Service internals (login, slash commands, install state) | DELETE | `/applications/{application_id}/guilds/{guild_id}/commands/{command_id}` |
| Service internals (login, slash commands, install state) | POST | `/interactions/{interaction_id}/{interaction_token}/callback` |
| Service internals (login, slash commands, install state) | GET | `/oauth2/@me` |
| Service internals (login, slash commands, install state) | GET | `/oauth2/applications/@me` |
| Service internals (login, slash commands, install state) | GET | `/users/@me` |
| Service internals (login, slash commands, install state) | PATCH | `/users/@me` |
| Service internals (login, slash commands, install state) | POST | `/users/@me/channels` |
| Service internals (login, slash commands, install state) | GET | `/users/@me/guilds` |
| Service internals (login, slash commands, install state) | DELETE | `/users/@me/guilds/{guild_id}` |
| Service internals (login, slash commands, install state) | GET | `/users/@me/guilds/{guild_id}/member` |

## Not exposed

| Reason | Method | Endpoint |
|---|---|---|
| Deprecated duplicate | GET | `/channels/{channel_id}/pins` |
| Deprecated duplicate | PUT | `/channels/{channel_id}/pins/{message_id}` |
| Deprecated duplicate | DELETE | `/channels/{channel_id}/pins/{message_id}` |
| Social SDK / games, not server admin | GET | `/applications/{application_id}/activity-instances/{instance_id}` |
| Social SDK / games, not server admin | POST | `/lobbies` |
| Social SDK / games, not server admin | PUT | `/lobbies` |
| Social SDK / games, not server admin | GET | `/lobbies/{lobby_id}` |
| Social SDK / games, not server admin | PATCH | `/lobbies/{lobby_id}` |
| Social SDK / games, not server admin | DELETE | `/lobbies/{lobby_id}` |
| Social SDK / games, not server admin | PATCH | `/lobbies/{lobby_id}/channel-linking` |
| Social SDK / games, not server admin | DELETE | `/lobbies/{lobby_id}/members/@me` |
| Social SDK / games, not server admin | POST | `/lobbies/{lobby_id}/members/@me/invites` |
| Social SDK / games, not server admin | POST | `/lobbies/{lobby_id}/members/bulk` |
| Social SDK / games, not server admin | PUT | `/lobbies/{lobby_id}/members/{user_id}` |
| Social SDK / games, not server admin | DELETE | `/lobbies/{lobby_id}/members/{user_id}` |
| Social SDK / games, not server admin | POST | `/lobbies/{lobby_id}/members/{user_id}/invites` |
| Social SDK / games, not server admin | GET | `/lobbies/{lobby_id}/messages` |
| Social SDK / games, not server admin | POST | `/lobbies/{lobby_id}/messages` |
| Social SDK / games, not server admin | PUT | `/lobbies/{lobby_id}/messages/{message_id}/moderation-metadata` |
| Social SDK / games, not server admin | PUT | `/partner-sdk/dms/{user_id_1}/{user_id_2}/messages/{message_id}/moderation-metadata` |
| Social SDK / games, not server admin | POST | `/partner-sdk/provisional-accounts/unmerge` |
| Social SDK / games, not server admin | POST | `/partner-sdk/provisional-accounts/unmerge/bot` |
| Social SDK / games, not server admin | POST | `/partner-sdk/token` |
| Social SDK / games, not server admin | POST | `/partner-sdk/token/bot` |
| Monetisation of the app itself | GET | `/applications/{application_id}/entitlements` |
| Monetisation of the app itself | POST | `/applications/{application_id}/entitlements` |
| Monetisation of the app itself | GET | `/applications/{application_id}/entitlements/{entitlement_id}` |
| Monetisation of the app itself | DELETE | `/applications/{application_id}/entitlements/{entitlement_id}` |
| Monetisation of the app itself | POST | `/applications/{application_id}/entitlements/{entitlement_id}/consume` |
| Monetisation of the app itself | GET | `/skus/{sku_id}/subscriptions` |
| Monetisation of the app itself | GET | `/skus/{sku_id}/subscriptions/{subscription_id}` |
| Monetisation of the app itself | GET | `/users/@me/applications/{application_id}/entitlements` |
| Acts as a user or group DM, not server admin | GET | `/applications/{application_id}/role-connections/metadata` |
| Acts as a user or group DM, not server admin | PUT | `/applications/{application_id}/role-connections/metadata` |
| Acts as a user or group DM, not server admin | PUT | `/channels/{channel_id}/recipients/{user_id}` |
| Acts as a user or group DM, not server admin | DELETE | `/channels/{channel_id}/recipients/{user_id}` |
| Acts as a user or group DM, not server admin | GET | `/channels/{channel_id}/users/@me/threads/archived/private` |
| Acts as a user or group DM, not server admin | GET | `/oauth2/userinfo` |
| Acts as a user or group DM, not server admin | GET | `/users/@me/applications/{application_id}/role-connection` |
| Acts as a user or group DM, not server admin | PUT | `/users/@me/applications/{application_id}/role-connection` |
| Acts as a user or group DM, not server admin | DELETE | `/users/@me/applications/{application_id}/role-connection` |
| Acts as a user or group DM, not server admin | GET | `/users/@me/connections` |
| Uses a webhook secret; never exposed to the AI | GET | `/webhooks/{webhook_id}/{webhook_token}` |
| Uses a webhook secret; never exposed to the AI | PATCH | `/webhooks/{webhook_id}/{webhook_token}` |
| Uses a webhook secret; never exposed to the AI | DELETE | `/webhooks/{webhook_id}/{webhook_token}` |
| Uses a webhook secret; never exposed to the AI | POST | `/webhooks/{webhook_id}/{webhook_token}/github` |
| Uses a webhook secret; never exposed to the AI | GET | `/webhooks/{webhook_id}/{webhook_token}/messages/@original` |
| Uses a webhook secret; never exposed to the AI | PATCH | `/webhooks/{webhook_id}/{webhook_token}/messages/@original` |
| Uses a webhook secret; never exposed to the AI | DELETE | `/webhooks/{webhook_id}/{webhook_token}/messages/@original` |
| Uses a webhook secret; never exposed to the AI | POST | `/webhooks/{webhook_id}/{webhook_token}/slack` |
| Not needed | POST | `/applications/{application_id}/attachment` |
| Not needed | GET | `/applications/{application_id}/emojis` |
| Not needed | POST | `/applications/{application_id}/emojis` |
| Not needed | GET | `/applications/{application_id}/emojis/{emoji_id}` |
| Not needed | PATCH | `/applications/{application_id}/emojis/{emoji_id}` |
| Not needed | DELETE | `/applications/{application_id}/emojis/{emoji_id}` |
| Not needed | POST | `/channels/{channel_id}/typing` |
| Not needed | GET | `/gateway` |
| Not needed | GET | `/guilds/{guild_id}/voice-states/@me` |
| Not needed | PATCH | `/guilds/{guild_id}/voice-states/@me` |
| Not needed | GET | `/guilds/{guild_id}/widget.json` |
| Not needed | GET | `/guilds/{guild_id}/widget.png` |
| Not needed | GET | `/oauth2/keys` |
| Needs the joining user's own OAuth token | PUT | `/guilds/{guild_id}/members/{user_id}` |
