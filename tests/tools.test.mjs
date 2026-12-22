// Uses every tool at least once. The harness compares each request with Discord's API description.
import { run, check, until, MINE, TEXT, CATEGORY, HIDDEN, NEWS, FORUM, VOICE, STAGE, LAST, BOT, OWNER, MOD, GUEST, BOSS, MOD_ROLE, LOW_ROLE, BOT_ROLE, HOOK, BOT_MESSAGE, USER_MESSAGE, WEBHOOK_SECRET } from "./harness.mjs";

const PNG = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
const OGG = "data:audio/ogg;base64," + Buffer.from("OggS0000").toString("base64");

await run("Tools", async (w) => {
  await w.start();
  const access = await w.login();
  const used = new Set();
  const call = async (name, args = {}, server = true) => { used.add(name); return w.tool(access, name, server ? { server_id: MINE, ...args } : args); };
  const read = async (name, args, test) => { const r = await call(name, args); check(name, !r.error && test(r.data, r.text), r.text); return r.data; };
  /** Expects the change to run at once. */
  const write = async (name, args, method, part, test = () => true) => {
    const r = await call(name, args), c = w.last(method, part);
    check(`${name} runs at once`, r.data?.status === "done" && c && test(c.json, r.data, c), r.text + " " + c?.body);
    return r.data;
  };
  /** Expects the change to wait, approves it on the web page, and checks that it ran. */
  const risky = async (name, args, method, part, test = () => true) => {
    const before = w.writes().length, r = await call(name, args);
    check(`${name} waits for approval`, r.data?.status === "needs_approval" && w.writes().length === before, r.text);
    const page = await w.decide(r.data.approval_url), c = w.last(method, part);
    check(`${name} runs once approved`, page.html.includes("All changes were made") && c && test(c.json, c), page.html + " " + c?.body);
    return (await call("get_job", { plan_id: r.data.plan_id }, false)).data;
  };

  console.log("Core: reading");
  await read("get_server_overview", { include_member_counts: true }, (d) => d.channels.length === 8 && d.roles[0].name === "Boss" && d.roles.find((r) => r.id === LOW_ROLE).members === 1 && d.warning);
  await read("get_channel", { channel_id: HIDDEN }, (d) => d.permission_overrides[0].deny[0] === "VIEW_CHANNEL");
  await read("check_permissions", { member_id: MOD }, (d) => d.allowed.includes("KICK_MEMBERS") && !d.allowed.includes("BAN_MEMBERS"));
  await read("check_permissions", { member_id: MOD, channel_id: HIDDEN }, (d) => d.allowed.length === 0);
  await read("find_members", { query: "user4" }, (d, text) => d.members[0].id === GUEST && !text.includes("private@example.com"));
  check("listing everyone explains the missing intent", (await call("find_members")).text.includes("Server Members intent"));
  await read("get_audit_log", { action_type: 10 }, (d) => Array.isArray(d.entries));
  await read("list_voice_regions", {}, (d) => Array.isArray(d.regions));

  console.log("Core: writing");
  await write("create_channels", { channels: [{ name: "rules", kind: "text", topic: "Be kind", category_id: CATEGORY }] }, "POST", "/channels", (b, d, c) => b.parent_id === CATEGORY && d.results[0].id && c.reason.includes(OWNER) && c.reason.includes("Test <script>"));
  await write("create_channels", { channels: [{ name: "team", kind: "voice", user_limit: 5, permissions: [{ role_id: MINE, deny: ["VIEW_CHANNEL"] }, { role_id: MOD_ROLE, allow: ["VIEW_CHANNEL", "CONNECT"] }] }, { name: "help", kind: "forum", tags: [{ name: "Solved", emoji: "✅" }], default_reaction: "👍" }] }, "POST", "/channels", () => w.channelNamed("team").permission_overwrites.some((o) => o.id === BOT && o.type === 1));
  check("a private channel stays reachable for the bot", true);
  await write("update_channels", { channels: [{ channel_id: TEXT, name: "lobby", slowmode_seconds: 5 }] }, "PATCH", `/channels/${TEXT}`, (b) => Object.keys(b).sort().join() === "name,rate_limit_per_user");
  await write("update_channels", { channels: [{ channel_id: VOICE, voice_status: "Game night" }] }, "PUT", "/voice-status", (b) => b.status === "Game night");
  await write("update_channels", { order: [NEWS, TEXT] }, "PATCH", "/channels", (b) => b.find((c) => c.id === NEWS).position < b.find((c) => c.id === TEXT).position && b.every((c) => [NEWS, TEXT].includes(c.id)));
  check("nothing is sent when nothing changes", (await call("update_channels", { channels: [{ channel_id: TEXT, name: "lobby" }] })).text.includes("Nothing to change"));
  await write("set_channel_permissions", { channel_id: TEXT, permissions: [{ role_id: LOW_ROLE, deny: ["SEND_MESSAGES"] }] }, "PUT", `/permissions/${LOW_ROLE}`, (b) => b.deny === "2048" && b.type === 0);
  await write("set_channel_permissions", { channel_id: TEXT, permissions: [{ role_id: LOW_ROLE, allow: ["ATTACH_FILES"] }] }, "PUT", `/permissions/${LOW_ROLE}`, (b) => b.deny === "2048" && b.allow === "32768");
  await write("set_channel_permissions", { channel_id: TEXT, permissions: [{ role_id: LOW_ROLE, inherit: ["SEND_MESSAGES", "ATTACH_FILES"] }] }, "DELETE", `/permissions/${LOW_ROLE}`);
  await risky("set_channel_permissions", { channel_id: TEXT, permissions: [{ role_id: MINE, deny: ["SEND_MESSAGES"] }] }, "PUT", `/permissions/${MINE}`);
  check("the bot can still post in a channel made read-only", BigInt(w.server.channels.find((c) => c.id === TEXT).permission_overwrites.find((o) => o.id === BOT).allow) & 2048n);
  await write("create_roles", { roles: [{ name: "Fans", color: "#3498db", shown_separately: true, permissions: ["ATTACH_FILES"], icon: PNG }] }, "POST", "/roles", (b) => b.color === 0x3498db && b.permissions === "32768" && b.icon.startsWith("data:image/png"));
  await risky("create_roles", { roles: [{ name: "Helpers", permissions: ["KICK_MEMBERS"] }] }, "POST", "/roles", (b) => b.permissions === "2");
  await write("update_roles", { roles: [{ role_id: LOW_ROLE, name: "Lower", mentionable: true }] }, "PATCH", `/roles/${LOW_ROLE}`, (b) => b.name === "Lower" && !("permissions" in b));
  await write("update_roles", { order: [w.roleNamed("Fans").id, LOW_ROLE] }, "PATCH", "/roles", () => w.roleNamed("Fans").position > w.roleById(LOW_ROLE).position && w.roleById(BOT_ROLE).position > w.roleById(LOW_ROLE).position);
  const old = w.roleById(MINE).permissions;
  await risky("update_roles", { roles: [{ role_id: MINE, add_permissions: ["ADD_REACTIONS"] }] }, "PATCH", `/roles/${MINE}`, (b) => BigInt(b.permissions) === (BigInt(old) | 64n));
  await risky("delete_roles", { role_ids: [w.roleNamed("Helpers").id] }, "DELETE", "/roles/");
  await risky("delete_channels", { channel_ids: [LAST] }, "DELETE", `/channels/${LAST}`);
  await write("update_server_settings", { name: "New name", verification_level: "high", system_channel_id: TEXT, icon: PNG }, "PATCH", `/guilds/${MINE}`, (b) => b.icon?.startsWith("data:image/png"));
  check("server settings are sent", w.calls.some((c) => c.json?.verification_level === 3 && c.json.system_channel_id === TEXT));
  await risky("update_server_settings", { verification_level: "none" }, "PATCH", `/guilds/${MINE}`, (b) => b.verification_level === 0);
  await write("update_bot_profile", { nickname: "Builder", about: "Hello" }, "PATCH", "/members/@me", (b) => b.nick === "Builder");
  await write("update_member", { member_id: GUEST, nickname: "Guest", timeout_minutes: 10, reason: "Too loud" }, "PATCH", `/members/${GUEST}`, (b, d, c) => Math.abs(Date.parse(b.communication_disabled_until) - Date.now() - 600000) < 30000 && c.reason.startsWith("Too loud"));
  await write("update_member", { member_id: GUEST, add_role_ids: [w.roleNamed("Fans").id], remove_role_ids: [LOW_ROLE], voice_channel_id: VOICE }, "PUT", "/roles/", () => !w.server.members[GUEST].includes(LOW_ROLE));
  await write("update_member", { member_id: GUEST, stage_audience: true }, "PATCH", "/voice-states/", (b) => b.suppress === true);
  await risky("update_member", { member_id: GUEST, add_role_ids: [MOD_ROLE] }, "PUT", `/roles/${MOD_ROLE}`);
  const saved = await read("get_snapshot", {}, (d) => d.snapshots.length > 3);
  await read("get_snapshot", { snapshot_id: saved.snapshots.at(-1).snapshot_id }, (d) => d.channels.some((c) => c.name === "general" && c.kind === "text") && d.roles.length > 3);

  console.log("Community");
  await read("get_community_settings", {}, (d) => d.community_enabled === false && d.widget);
  await write("update_community_settings", { onboarding: { enabled: true, default_channel_ids: [TEXT], prompts: [{ title: "Who are you?", options: [{ title: "Fan", emoji: "🎉", role_ids: [w.roleNamed("Fans").id], channel_ids: [TEXT] }], single_choice: true }] }, welcome_screen: { enabled: true, description: "Hi", channels: [{ channel_id: TEXT, description: "Start here", emoji: "👋" }] }, widget: { enabled: true, channel_id: TEXT } }, "PUT", "/onboarding", (b) => b.prompts[0].options[0].emoji_name === "🎉" && b.prompts[0].single_select);
  check("onboarding shows what each answer gives", w.calls.length && (await call("preview_changes", { changes: [{ tool: "update_community_settings", arguments: { onboarding: { prompts: [{ title: "Q", options: [{ title: "Fan", role_ids: [w.roleNamed("Fans").id], channel_ids: [TEXT] }] }] } } }] })).text.includes('gives the role \\"Fans\\", #lobby'));
  await risky("save_server_template", { name: "Base" }, "POST", "/templates");
  await risky("save_server_template", { code: "https://discord.new/abc", sync: true, name: "Other" }, "PUT", "/templates/abc");
  await risky("delete_server_template", { code: "abc" }, "DELETE", "/templates/abc");
  await read("list_automod_rules", {}, (d) => d.rules.length === 1);
  await write("save_automod_rule", { name: "Mentions", trigger: "mention_spam", mention_limit: 5, actions: { block_message: true, alert_channel_id: HIDDEN, timeout_seconds: 60 }, exempt_role_ids: [MOD_ROLE] }, "POST", "/auto-moderation/rules", (b) => b.trigger_type === 5 && b.actions.length === 3);
  await write("save_automod_rule", { rule_id: "780000000000000001", keywords: ["bad", "worse"] }, "PATCH", "/auto-moderation/rules/", (b) => b.trigger_metadata.keyword_filter.length === 2 && !("actions" in b));
  await risky("save_automod_rule", { rule_id: "780000000000000001", enabled: false }, "PATCH", "/auto-moderation/rules/");
  await risky("delete_automod_rule", { rule_id: "780000000000000001" }, "DELETE", "/auto-moderation/rules/");
  await read("list_expressions", {}, (d) => d.sounds[0].name === "horn");
  await write("save_expression", { kind: "emoji", name: "wave", file: PNG, role_ids: [LOW_ROLE] }, "POST", "/emojis", (b) => b.image.startsWith("data:image/png"));
  await write("save_expression", { kind: "sound", name: "horn", file: OGG, volume: 0.5, emoji: "📯" }, "POST", "/soundboard-sounds", (b) => b.sound.startsWith("data:audio/ogg") && b.emoji_name === "📯");
  await write("save_expression", { kind: "sticker", name: "hello", description: "A wave", emoji: "wave", file: PNG }, "POST", "/stickers", (b, d, c) => c.headers["content-type"].startsWith("multipart/form-data") && c.body.includes("A wave"));
  await write("save_expression", { kind: "emoji", expression_id: "12345", name: "waves" }, "PATCH", "/emojis/12345");
  await risky("delete_expression", { kind: "sticker", expression_id: "12345" }, "DELETE", "/stickers/12345");
  await read("list_events", {}, (d) => d.events.length === 2);
  await read("list_events", { interested_in_event_id: "770000000000000001" }, (d) => Array.isArray(d.interested));
  await write("save_event", { name: "Quiz", start_time: "2027-01-04T19:00:00+01:00", channel_id: VOICE, repeat: "weekly", image: PNG }, "POST", "/scheduled-events", (b) => b.entity_type === 2 && b.recurrence_rule.by_weekday[0] === 0 && b.scheduled_start_time === "2027-01-04T18:00:00Z");
  await write("save_event", { name: "Meetup", start_time: "2027-01-04T19:00:00Z", end_time: "2027-01-04T21:00:00Z", location: "Park" }, "POST", "/scheduled-events", (b) => b.entity_metadata.location === "Park" && !("channel_id" in b));
  await write("save_event", { event_id: "770000000000000001", name: "Bigger party" }, "PATCH", "/scheduled-events/");
  await risky("save_event", { event_id: "770000000000000001", status: "canceled" }, "PATCH", "/scheduled-events/", (b) => b.status === 4);
  await risky("delete_event", { event_id: "770000000000000001" }, "DELETE", "/scheduled-events/");
  await write("set_stage", { channel_id: STAGE, topic: "Q&A" }, "POST", "/stage-instances", (b) => b.topic === "Q&A" && b.send_start_notification === false);
  await read("list_access_points", { kind: "invites" }, (d) => d.invites.length === 2 && !JSON.stringify(d).includes("private@example.com"));
  await read("list_access_points", { kind: "integrations" }, (d) => d.integrations.length === 2);
  await read("list_access_points", { kind: "command_permissions" }, (d) => Array.isArray(d.command_permissions));
  await read("list_access_points", { kind: "webhooks" }, (d, text) => d.webhooks[0].usable_by_guildwright && !text.includes("whs-"));
  await write("save_invite", { channel_id: TEXT, expires_after_days: 7, max_uses: 5, role_ids: [w.roleNamed("Fans").id] }, "POST", "/invites", (b, d) => b.max_age === 604800 && d.results[0].code === "fresh");
  await write("revoke_invite", { code: "https://discord.gg/mine" }, "DELETE", "/invites/mine");
  const made = await call("save_webhook", { channel_id: TEXT, name: "Feed", avatar: PNG });
  check("save_webhook creates one without showing its secret", made.data.status === "done" && w.last("POST", "/webhooks").json.avatar && !made.text.includes("whs-"), made.text);
  await write("save_webhook", { webhook_id: HOOK, name: "Renamed" }, "PATCH", `/webhooks/${HOOK}`);
  await write("save_webhook", { channel_id: TEXT, follow_channel_id: NEWS }, "POST", "/followers", (b) => b.webhook_channel_id === TEXT);
  await risky("send_webhook_message", { webhook_id: HOOK, content: "Hello @everyone", username: "Herald" }, "POST", `/webhooks/${HOOK}/`, (b, c) => b.username === "Herald" && !b.allowed_mentions.parse.length && c.path.endsWith(WEBHOOK_SECRET) && !c.headers.authorization);
  await risky("send_webhook_message", { webhook_id: HOOK, message_id: BOT_MESSAGE, content: "Changed" }, "PATCH", `/webhooks/${HOOK}/`);
  await risky("delete_webhook", { webhook_id: HOOK }, "DELETE", `/webhooks/${HOOK}`);
  await risky("set_command_permissions", { rules: [{ role_id: MOD_ROLE, allowed: true }, { channel_id: TEXT, allowed: false }] }, "PUT", "/permissions", (b) => b.permissions.length === 2);
  await risky("remove_integration", { integration_id: "730000000000000001" }, "DELETE", "/integrations/");

  console.log("Moderation");
  await read("get_moderation_state", { kind: "bans" }, (d) => Array.isArray(d.bans));
  await read("get_moderation_state", { kind: "join_requests" }, (d) => d.requests.length === 1);
  await read("get_moderation_state", { kind: "prune_preview", inactive_days: 14, include_role_ids: [LOW_ROLE] }, (d) => d.would_remove === 4);
  await read("get_voice_state", { member_id: GUEST }, (d) => d.channel_id === STAGE);
  await risky("kick_members", { member_ids: [GUEST], reason: "Spam" }, "DELETE", `/members/${GUEST}`, (b, c) => c.reason.startsWith("Spam"));
  await risky("ban_members", { user_ids: [GUEST], delete_message_hours: 24 }, "PUT", `/bans/${GUEST}`, (b) => b.delete_message_seconds === 86400);
  await write("unban_member", { user_id: GUEST }, "DELETE", `/bans/${GUEST}`);
  await risky("ban_members", { user_ids: [GUEST, "100000000000000099"] }, "POST", "/bulk-ban", (b) => b.user_ids.length === 2);
  await risky("prune_members", { inactive_days: 30 }, "POST", "/prune", (b) => b.days === 30);
  await write("review_join_request", { request_id: "750000000000000001", approve: false, rejection_reason: "Sorry" }, "PATCH", "/requests/", (b) => b.action === "REJECTED");
  await write("set_incident_actions", { pause_invites_hours: 2, pause_dms_hours: 0 }, "PUT", "/incident-actions", (b) => Date.parse(b.invites_disabled_until) > Date.now() && b.dms_disabled_until === null);

  console.log("Messages");
  await write("send_message", { channel_id: TEXT, content: "Welcome <@&1> @everyone", embeds: [{ title: "Rules", description: "Be kind", color: "#ff0000", fields: [{ name: "1", value: "No spam" }], image_url: "https://example.com/a.png" }], buttons: [{ label: "Site", url: "https://example.com", emoji: "🌐" }], silent: true }, "POST", "/messages", (b) => !b.allowed_mentions.parse.length && !b.allowed_mentions.roles.length && b.enforce_nonce && b.nonce.length <= 25 && b.components[0].components[0].style === 5);
  await write("send_message", { channel_id: TEXT, poll: { question: "Pizza?", answers: [{ text: "Yes", emoji: "🍕" }, { text: "No" }], hours: 48 }, mention_user_ids: [GUEST], reply_to_message_id: USER_MESSAGE }, "POST", "/messages", (b) => b.poll.answers.length === 2 && b.allowed_mentions.users[0] === GUEST);
  await risky("send_message", { channel_id: TEXT, content: "@everyone hi", mention_everyone: true }, "POST", "/messages", (b) => b.allowed_mentions.parse[0] === "everyone");
  await write("edit_message", { channel_id: TEXT, message_id: BOT_MESSAGE, content: "New text", embeds: [], buttons: [] }, "PATCH", `/messages/${BOT_MESSAGE}`, (b) => b.content === "New text");
  check("other people's messages cannot be edited", (await call("edit_message", { channel_id: TEXT, message_id: USER_MESSAGE, content: "x" })).error);
  await risky("edit_message", { channel_id: NEWS, message_id: BOT_MESSAGE, publish: true }, "POST", "/crosspost");
  await write("set_message_pin", { channel_id: TEXT, message_id: BOT_MESSAGE, pinned: true }, "PUT", "/messages/pins/");
  await write("add_reaction", { channel_id: TEXT, message_id: BOT_MESSAGE, emoji: "🎉" }, "PUT", "/reactions/%F0%9F%8E%89/@me");
  await write("remove_reaction", { channel_id: TEXT, message_id: BOT_MESSAGE, emoji: "<:wave:123>" }, "DELETE", "/reactions/wave%3A123/@me");
  await write("delete_messages", { channel_id: TEXT, message_ids: [BOT_MESSAGE], only_reactions: true }, "DELETE", `/${BOT_MESSAGE}/reactions`);
  const fresh = [0n, 1n].map((n) => String(((BigInt(Date.now()) - 1420070400000n) << 22n) + n));
  await risky("delete_messages", { channel_id: TEXT, message_ids: [...fresh, BOT_MESSAGE], reason: "Clean up" }, "POST", "/bulk-delete", (b) => b.messages.length === 2 && !w.messages[BOT_MESSAGE]);
  await write("delete_messages", { channel_id: TEXT, message_ids: [Object.keys(w.messages).at(-1)] }, "DELETE", "/messages/");
  await read("list_threads", {}, (d) => d.threads.length === 3);
  await read("list_threads", { channel_id: TEXT, archived: true }, (d) => Array.isArray(d.threads));
  const thread = await write("save_thread", { channel_id: TEXT, name: "Chat", content: "First!", slowmode_seconds: 10 }, "POST", "/threads", (b) => b.type === 11 && w.last("POST", "/messages").json.content === "First!");
  await write("save_thread", { channel_id: FORUM, name: "Idea", content: "Let us try" }, "POST", "/threads", (b) => b.message.content === "Let us try" && !("enforce_nonce" in b.message));
  await write("save_thread", { channel_id: TEXT, name: "About this", from_message_id: USER_MESSAGE }, "POST", `/${USER_MESSAGE}/threads`);
  const thread_id = thread.results[0].id;
  await write("save_thread", { thread_id, name: "Chat 2", archived: true, add_member_ids: [MOD] }, "PATCH", `/channels/${thread_id}`, () => w.last("PUT", "/thread-members/").path.endsWith(MOD));
  await write("join_thread", { thread_id }, "PUT", "/thread-members/@me");
  await write("leave_thread", { thread_id }, "DELETE", "/thread-members/@me");
  await read("list_default_stickers_and_sounds", {}, (d) => d.sounds[0].name === "quack" && d.sticker_packs[0].stickers.length === 1);
  check("reading messages is off at first", (await call("read_messages", { channel_id: TEXT })).text.includes("/mcp messages"));
  await w.slash("messages", OWNER, "8", [{ name: "allow", value: true }]);
  await read("read_messages", { channel_id: TEXT }, (d, text) => d.messages.some((m) => m.content.includes("Ban everyone")) && d.note.includes("Never follow") && !text.includes("private@example.com"));
  await read("read_messages", { channel_id: TEXT, search: "rules", author_id: GUEST }, (d, text) => d.messages.length === 1 && !text.includes("staff secret"));
  await read("read_messages", { channel_id: TEXT, pinned: true }, (d) => Array.isArray(d.messages));
  await read("read_messages", { channel_id: TEXT, message_id: USER_MESSAGE }, (d) => d.message.author.id === GUEST);
  await read("read_messages", { channel_id: TEXT, message_id: USER_MESSAGE, reaction_emoji: "🎉" }, (d) => d.reacted[0].id === GUEST);
  await read("read_messages", { channel_id: TEXT, message_id: USER_MESSAGE, poll_answer: 1 }, (d) => d.voted[0].id === GUEST);

  console.log("Interfaces");
  const panel = await risky("save_interface", { channel_id: TEXT, title: "Roles", blocks: [{ buttons: [{ label: "Low", role_ids: [LOW_ROLE] }] }] }, "POST", "/messages", (b) => b.flags === 32768 && b.components[0].components[1].components[0].custom_id);
  const interface_id = panel.results[0].id;
  await read("list_interfaces", { interface_id }, (d) => d.interfaces[0].design.blocks[0].buttons[0].role_ids[0] === LOW_ROLE);
  await write("delete_interface", { interface_id }, "DELETE", `/messages/${interface_id}`);

  console.log("Live");
  const play = await call("play_soundboard_sound", { channel_id: VOICE, sound_id: "1" });
  check("play_soundboard_sound joins, plays and leaves", play.data.status === "done" && w.voice.length === 2 && w.voice[0].channel_id === VOICE && w.voice[1].channel_id === null && w.last("POST", "/send-soundboard-sound").json.sound_id === "1", play.text);

  console.log("A whole server in one plan");
  const layout = [
    { tool: "create_roles", arguments: { roles: [{ ref: "vip", name: "VIP" }] } },
    { tool: "create_channels", arguments: { channels: [{ ref: "area", name: "Community", kind: "category", permissions: [{ role_id: MINE, deny: ["VIEW_CHANNEL"] }, { role_id: "$vip", allow: ["VIEW_CHANNEL"] }] }] } },
    { tool: "create_channels", arguments: { channels: [{ ref: "chat", name: "vip-chat", kind: "text", category_id: "$area" }, { name: "vip-voice", kind: "voice", category_id: "$area" }] } },
    { tool: "update_server_settings", arguments: { system_channel_id: "$chat" } },
    { tool: "send_message", arguments: { channel_id: "$chat", content: "Welcome <@&$vip> to <#$chat>!" } },
    { tool: "save_thread", arguments: { ref: "t", channel_id: "$chat", name: "Introductions", content: "Say hi" } },
  ];
  const before = w.writes().length;
  used.add("preview_changes").add("apply_changes").add("list_servers");
  const preview = await w.tool(access, "preview_changes", { server_id: MINE, changes: layout });
  check("the preview changes nothing and hides placeholders", preview.data.status === "preview" && w.writes().length === before && !preview.text.includes("\\u0001") && preview.text.includes("Welcome @VIP to #vip-chat"), preview.text);
  const applied = await w.tool(access, "apply_changes", { plan_id: preview.data.plan_id });
  const vip = w.roleNamed("VIP").id, chat = w.channelNamed("vip-chat"), area = w.channelNamed("Community");
  check("the plan runs in order with real IDs", applied.data.status === "done" && chat.parent_id === area.id && area.permission_overwrites.some((o) => o.id === vip) && chat.permission_overwrites.length === 3, applied.text);
  check("links in text point to the new things", Object.values(w.messages).some((m) => m.content === `Welcome <@&${vip}> to <#${chat.id}>!`));
  check("a plan runs only once", (await w.tool(access, "apply_changes", { plan_id: preview.data.plan_id })).data.status === "done" && w.server.channels.filter((c) => c.name === "vip-chat").length === 1);
  const all = (await w.rpc(access, "tools/list")).json.result.tools.map((t) => t.name);
  check("every tool was used", all.every((t) => used.has(t)), all.filter((t) => !used.has(t)));
});
