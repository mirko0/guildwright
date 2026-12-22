// Buttons and menus for members: building them, using them, and what must never work.
import { run, check, until, bit, MINE, THEIRS, TEXT, CATEGORY, HIDDEN, OWNER, MOD, GUEST, BOSS, MOD_ROLE, LOW_ROLE, BOT_ROLE, HOOK, FOREIGN_HOOK, BOT_MESSAGE } from "./harness.mjs";

const COMPONENTS = 1 << 15, PRIVATE = 64;

await run("Interfaces", async (w) => {
  await w.start();
  const owner = await w.login();
  const call = (name, args, access = owner) => w.tool(access, name, { server_id: MINE, ...args });
  const refused = async (name, args, expect, tool = "save_interface", access = owner) => {
    const before = w.writes().length, r = await call(tool, args, access);
    check(name, r.error && r.text.includes(expect) && w.writes().length === before, r.text);
  };
  /** Saves, approving it if `approval` says that this must be necessary. Returns the message. */
  const save = async (name, args, approval, access = owner, user = OWNER) => {
    const before = w.writes().length, r = await call("save_interface", args, access);
    check(`${name} ${approval ? "waits for approval" : "needs no approval"}`, r.data?.status === (approval ? "needs_approval" : "done") && (!approval || w.writes().length === before), r.text);
    if (approval) { const page = (await w.decide(r.data.approval_url, user)).html; check(`${name}: approved`, page.includes("All changes were made"), page); }
    const job = approval ? (await w.tool(access, "get_job", { plan_id: r.data.plan_id })).data : r.data;
    return w.messages[args.interface_id ?? job.results.at(-1).id];
  };
  /** All buttons and menus of a message, by label. */
  const controls = (message) => {
    const found = {}, look = (part) => { if (part?.custom_id || part?.url) found[part.label ?? part.placeholder] = part; for (const p of [...(part?.components ?? []), part?.accessory].filter(Boolean)) look(p); };
    message.components.forEach(look);
    return found;
  };
  const has = (user, role) => w.server.members[user].includes(role);
  const roleWrites = () => w.calls.filter((c) => c.path.includes("/members/") && c.path.includes("/roles/") && c.method !== "GET").length;
  const simple = (more = {}) => ({ channel_id: TEXT, title: "Pick", blocks: [{ buttons: [{ label: "Low", role_ids: [LOW_ROLE] }] }], ...more });
  const changeRole = async (id, change) => { Object.assign(w.roleById(id), change); w.event("GUILD_ROLE_UPDATE", { guild_id: MINE, role: w.roleById(id) }); await new Promise((r) => setTimeout(r, 200)); };

  console.log("Building");
  const layout = [
    { tool: "create_roles", arguments: { roles: [{ ref: "news", name: "News" }, { ref: "red", name: "Red" }, { ref: "blue", name: "Blue" }] } },
    { tool: "save_interface", arguments: { channel_id: TEXT, title: "Choose your roles", color: "#3498db", blocks: [
      { text: "Welcome! <@&$news> is for updates." }, { divider: true }, { image_url: "https://example.com/a.png" },
      { buttons: [{ label: "News", emoji: "📣", text: "**News**\nNew versions", role_ids: ["$news"], reply: "You will hear from us." }, { label: "Leave", color: "red", role_ids: ["$news"], mode: "take" }, { label: "Help", reply: "Ask in <#" + TEXT + ">." }, { label: "Site", url: "https://example.com" }, { label: "Members", reply: "Secret", needs_role_id: LOW_ROLE }] },
      { menu: { label: "Colour", options: [{ label: "Red", role_ids: ["$red"], description: "Warm" }, { label: "Blue", role_ids: ["$blue"], emoji: "🔵" }] } },
      { menu: { label: "Topics", several: true, options: [{ label: "News", role_ids: ["$news"] }, { label: "Red", role_ids: ["$red"] }] } },
      { menu: { label: "Questions", options: [{ label: "Price?", reply: "Free." }, { label: "Source?", reply: "Rust." }] } },
    ] } },
  ];
  const preview = await w.tool(owner, "preview_changes", { server_id: MINE, changes: layout });
  check("the preview says what each control does", preview.data.status === "needs_approval" && ['button \\"News\\": gives or takes \\"News\\"', "Ask in <#", "opens https://example.com", "one role at a time", 'members can change these roles by themselves: \\"Blue\\", \\"News\\", \\"Red\\"'].every((t) => preview.text.includes(t)) && !preview.text.includes("\\u0001"), preview.text);
  const page = await w.decide(preview.data.approval_url);
  const roles = Object.fromEntries(["News", "Red", "Blue"].map((n) => [n, w.roleNamed(n)?.id]));
  // Discord announces new roles and channels to the bot.
  for (const id of Object.values(roles)) w.event("GUILD_ROLE_CREATE", { guild_id: MINE, role: w.roleById(id) });
  await new Promise((r) => setTimeout(r, 200));
  const post = w.last("POST", "/messages").json, main = Object.values(w.messages).findLast((m) => m.components);
  check("the message is made of components only", page.html.includes("All changes were made") && post.flags === COMPONENTS && post.content === undefined && post.enforce_nonce && !post.allowed_mentions.parse.length && post.components[0].type === 17 && post.components[0].accent_color === 0x3498db, page.html);
  check("text links to roles made in the same plan", JSON.stringify(post).includes(`<@&${roles.News}>`));
  const main_ = controls(main);
  check("a button stands beside its text", post.components[0].components.some((p) => p.type === 9 && p.accessory.label === "News" && p.components[0].content.includes("New versions")));
  check("role menus open from a button, question menus directly", main_.Colour.type === 2 && main_.Questions.type === 3 && main_.Questions.options.length === 2);

  const listed = (await call("list_interfaces", {})).data;
  check("it is listed", listed.interfaces.length === 1 && listed.interfaces[0].interface_id === main.id && listed.interfaces[0].problems === undefined && !listed.interfaces[0].design, listed);
  const design = (await call("list_interfaces", { interface_id: main.id })).data.interfaces[0].design;
  check("its design can be read back with real IDs", design.blocks[3].buttons[0].role_ids[0] === roles.News && design.blocks[0].text.includes(roles.News) && !("menu" in design.blocks[0]), design);

  console.log("Clicking");
  let r = await w.click(GUEST, main.id, main_.News.custom_id);
  const put = w.last("PUT", "/roles/");
  check("a button gives a role and confirms privately", r.type === 5 && r.flags === PRIVATE && has(GUEST, roles.News) && r.text === "You will hear from us.", r);
  check("Discord's audit log says why", put.reason.includes("Chosen by the member") && put.path.includes(GUEST), put.reason);
  r = await w.click(GUEST, main.id, main_.News.custom_id);
  check("a second click takes it away", !has(GUEST, roles.News) && r.text === `Removed: <@&${roles.News}>.`, r);
  let before = roleWrites();
  r = await w.click(GUEST, main.id, main_.Leave.custom_id);
  check("nothing to take means no request", r.type === 4 && r.flags === PRIVATE && r.text.includes("Nothing changed") && roleWrites() === before, r);
  r = await w.click(GUEST, main.id, main_.Help.custom_id);
  check("a private answer comes at once and notifies nobody", r.type === 4 && r.flags === PRIVATE && r.text === `Ask in <#${TEXT}>.` && r.data.allowed_mentions.parse.length === 0, r);
  r = await w.click(GUEST, main.id, main_.Questions.custom_id, { values: ["1"] });
  check("a question menu answers", r.type === 4 && r.text === "Rust.", r);
  check("a needed role lets its members in", (await w.click(GUEST, main.id, main_.Members.custom_id)).text === "Secret");
  r = await w.click(OWNER, main.id, main_.Members.custom_id);
  check("and nobody else", r.text.includes("You need the role") && !r.text.includes("Secret"), r);

  r = await w.click(MOD, main.id, main_.Colour.custom_id);
  check("a role menu opens privately", r.type === 4 && r.flags === PRIVATE && r.menu.max_values === 1 && r.menu.min_values === 0 && r.menu.options.every((o) => !o.default), r);
  r = await w.click(MOD, "1", r.menu.custom_id, { values: ["0"] });
  check("choosing gives the role and the menu shows it", r.type === 6 && has(MOD, roles.Red) && r.menu.options[0].default, r);
  r = await w.click(MOD, "1", r.menu.custom_id, { values: ["1"] });
  check("another choice replaces it", has(MOD, roles.Blue) && !has(MOD, roles.Red) && has(MOD, MOD_ROLE), r);
  r = await w.click(MOD, "1", r.menu.custom_id, { values: [] });
  check("choosing nothing drops it", !has(MOD, roles.Blue) && has(MOD, MOD_ROLE), r);
  r = await w.click(MOD, "1", (await w.click(MOD, main.id, main_.Topics.custom_id)).menu.custom_id, { values: ["0", "1"] });
  check("a menu can allow several", has(MOD, roles.News) && has(MOD, roles.Red) && r.menu.options.every((o) => o.default), r);

  console.log("Editing");
  const edited = { interface_id: main.id, ...structuredClone(design) };
  edited.blocks[0].text = "New text";
  edited.blocks[3].buttons[2].reply = "New answer";
  await save("changing texts", edited, false);
  const now = controls(main);
  check("the same message is updated", JSON.stringify(main.components).includes("New text") && w.last("PATCH", "/messages/").path.endsWith(main.id));
  check("a changed control gets a new ID", now.Help.custom_id !== main_.Help.custom_id);
  r = await w.click(BOSS, main.id, main_.Help.custom_id);
  check("an outdated button does nothing", r.text.includes("just changed"), r);
  check("the new one answers", (await w.click(BOSS, main.id, now.Help.custom_id)).text === "New answer");
  edited.blocks[3].buttons[1].mode = "give";
  await save("changing what happens with roles", edited, true);
  check("unchanged controls keep their ID", controls(main).News.custom_id === now.News.custom_id && controls(main).Leave.custom_id !== now.Leave.custom_id);
  await refused("it cannot move", { ...edited, channel_id: TEXT }, "stays where it is");
  await refused("edit_message leaves it alone", { channel_id: TEXT, message_id: main.id, content: "x" }, "save_interface", "edit_message");
  const faq = await save("an interface without roles", { channel_id: TEXT, title: "FAQ", blocks: [{ buttons: [{ label: "Why?", reply: "Because." }] }] }, false);

  console.log("Under a webhook's name");
  const hooked = await save("a webhook", { ...simple({ channel_id: undefined }), webhook_id: HOOK }, true);
  const sent = w.last("POST", `/webhooks/${HOOK}/`);
  check("Discord is asked to accept the buttons", hooked.webhook_id === HOOK && sent.query.get("with_components") === "true" && sent.query.get("wait") === "true");
  r = await w.click(BOSS, hooked.id, controls(hooked).Low.custom_id);
  check("its buttons work", has(BOSS, LOW_ROLE), r);
  await save("editing it", { interface_id: hooked.id, title: "Pick one", blocks: simple().blocks }, true);
  check("the edit goes through the webhook", w.last("PATCH", `/webhooks/${HOOK}/`).path.endsWith(hooked.id));
  await refused("another server's webhook", { ...simple({ channel_id: undefined }), webhook_id: FOREIGN_HOOK }, "no such webhook");
  w.webhooks[HOOK].application_id = "740000000000000001";
  await refused("another bot's webhook", { ...simple({ channel_id: undefined }), webhook_id: HOOK }, "created with save_webhook");
  w.webhooks[HOOK].application_id = "900000000000000001";

  console.log("Bad designs");
  const one = (block) => ({ channel_id: TEXT, title: "x", blocks: [block] });
  await refused("nothing to use", one({ text: "hi" }), "nothing to use");
  await refused("a button without effect", one({ buttons: [{ label: "x" }] }), "does nothing");
  await refused("two things in one block", one({ text: "a", divider: true }), "exactly one");
  await refused("a script as an address", one({ buttons: [{ label: "x", url: "javascript:alert(1)" }] }), "not a web address");
  await refused("a menu that mixes roles and answers", one({ menu: { label: "x", options: [{ label: "a", role_ids: [LOW_ROLE] }, { label: "b", reply: "c" }] } }), "all options");
  await refused("too many parts", one({ buttons: Array.from({ length: 14 }, (_, i) => ({ label: "b" + i, text: "t", reply: "r" })) }), "40 parts");
  await refused("too much text", { ...one({ text: "a".repeat(3999) }), blocks: [{ text: "a".repeat(3999) }, { buttons: [{ label: "x", reply: "y" }] }] }, "4000");
  await refused("an unknown interface", { ...simple({ channel_id: undefined }), interface_id: BOT_MESSAGE }, "no such interface");

  console.log("Gaining power");
  await refused("a role with powerful permissions", simple({ blocks: [{ buttons: [{ label: "x", role_ids: [MOD_ROLE] }] }] }), "never give themselves");
  await refused("the same in a menu", one({ menu: { label: "x", options: [{ label: "a", role_ids: [MOD_ROLE] }] } }), "never give themselves");
  await refused("a role of a bot", simple({ blocks: [{ buttons: [{ label: "x", role_ids: [BOT_ROLE], mode: "take" }] }] }), "cannot be taken");
  await refused("everyone", simple({ blocks: [{ buttons: [{ label: "x", role_ids: [MINE] }] }] }), "cannot be given");
  await w.grant(MOD, "full");
  const mod = await w.login(MOD);
  await w.grant(GUEST, "full");
  const guest = await w.login(GUEST);
  await refused("someone else's interface", { interface_id: faq.id, title: "x", blocks: [{ buttons: [{ label: "x", reply: "y" }] }] }, "MANAGE_MESSAGES", "save_interface", guest);
  w.roleNamed("Blue").position = w.roleById(MOD_ROLE).position + 1;
  await refused("a role above the user's own", simple({ blocks: [{ buttons: [{ label: "x", role_ids: [roles.Blue] }] }] }), "not below your own", "save_interface", mod);

  const low = await save("a simple button", simple(), true), lowButton = controls(low).Low.custom_id;
  before = roleWrites();
  await changeRole(LOW_ROLE, { permissions: String(bit(2)) });
  r = await w.click(OWNER, low.id, lowButton);
  check("a role that became powerful is no longer given", r.text.includes("BAN_MEMBERS") && !has(OWNER, LOW_ROLE) && roleWrites() === before, r);
  const problems = (await call("list_interfaces", {})).data.interfaces.find((i) => i.interface_id === low.id).problems;
  check("the AI is told about it", problems?.[0].includes("powerful permissions"), problems);
  await changeRole(LOW_ROLE, { permissions: "0" });
  const general = w.server.channels.find((c) => c.id === TEXT), overwrites = general.permission_overwrites;
  general.permission_overwrites = [...overwrites, { id: LOW_ROLE, type: 0, allow: String(bit(13)), deny: "0" }];
  w.event("CHANNEL_UPDATE", general); await new Promise((r) => setTimeout(r, 200));
  r = await w.click(OWNER, low.id, lowButton);
  check("also when only one channel gives the power", r.text.includes("MANAGE_MESSAGES") && !has(OWNER, LOW_ROLE), r);
  general.permission_overwrites = overwrites; w.event("CHANNEL_UPDATE", general);
  await changeRole(LOW_ROLE, { position: 50 });
  r = await w.click(OWNER, low.id, lowButton);
  check("a role above the bot's is explained", r.text.includes("drag it higher") && !has(OWNER, LOW_ROLE), r);
  await changeRole(LOW_ROLE, { position: 1 });
  r = await w.click(OWNER, low.id, lowButton);
  check("it works again when that is undone", has(OWNER, LOW_ROLE), r);
  const staff = w.server.channels.find((c) => c.id === HIDDEN);
  staff.permission_overwrites.push({ id: roles.Red, type: 0, allow: "1024", deny: "0" });
  const opens = await call("save_interface", simple({ blocks: [{ buttons: [{ label: "x", role_ids: [roles.Red] }] }] }));
  check("a role that opens a private channel says so", opens.data?.status === "needs_approval" && (await w.openApproval(opens.data.approval_url)).html.includes("access to 1 private channel"), opens.text);

  console.log("Forged and foreign clicks");
  before = roleWrites();
  check("a changed click is refused", (await w.click(MOD, low.id, lowButton, { tamper: true })).status === 401);
  check("an old click is refused", (await w.click(MOD, low.id, lowButton, { age: 600 })).status === 401);
  check("a click from another server", (await w.click(MOD, low.id, lowButton, { guild: THEIRS })).text.includes("no longer active"));
  check("a menu that names another interface", (await w.click(MOD, "1", `${lowButton}:123456789012345678`)).text.includes("no longer active"));
  check("a control of someone else's message", (await w.click(MOD, low.id, "other:thing")).text.includes("does not work here"));
  check("none of them changed a role", roleWrites() === before);

  console.log("Switching off");
  await w.slash("pause", OWNER, "8");
  r = await w.click(BOSS, faq.id, controls(faq)["Why?"].custom_id);
  check("pausing the AI leaves buttons working", r.text === "Because.", r);
  await w.slash("resume", OWNER, "8");
  const allow = (value) => [{ name: "allow", value }];
  check("an ordinary member cannot switch them off", (await w.slash("interfaces", GUEST, "0", allow(false))).text.includes("Only the server owner"));
  check("an administrator can", (await w.slash("interfaces", BOSS, "8", allow(false))).text.includes("no longer do anything"));
  before = roleWrites();
  check("then clicks do nothing", (await w.click(BOSS, low.id, lowButton)).text.includes("switched this off") && roleWrites() === before);
  await refused("and the AI cannot make new ones", simple(), "/mcp interfaces");
  check("only the owner turns them on", (await w.slash("interfaces", BOSS, "8", allow(true))).text.includes("Only the server owner") && (await w.slash("interfaces", OWNER, "8", allow(true))).text.includes("again"));
  check("status counts them", (await w.slash("status", OWNER, "8")).text.includes("interface(s) for members"));

  console.log("Discord refuses");
  w.hook = (c) => (c.path.includes("/roles/") && c.method === "PUT" ? { status: 403, body: { message: "Missing Permissions", code: 50013 } } : undefined);
  r = await w.click(BOSS, main.id, now.News.custom_id);
  check("the member hears about it, without details", r.type === 5 && r.text.includes("did not accept") && !has(BOSS, roles.News), r);
  let lost = 0;
  w.hook = (c) => (c.path.includes("@original") && !lost++ ? { status: 404, body: { message: "Unknown Webhook", code: 10015 } } : undefined);
  r = await w.click(BOSS, main.id, now.News.custom_id);
  check("an answer that came too early is sent again", lost === 2 && r.text === "You will hear from us.", r);
  w.hook = null;

  console.log("Deleting");
  await refused("someone else's, without Manage Messages", { interface_id: faq.id }, "MANAGE_MESSAGES", "delete_interface", guest);
  await refused("reading someone else's private answers", { interface_id: faq.id }, "MANAGE_MESSAGES", "list_interfaces", guest);
  r = await call("delete_interface", { interface_id: faq.id });
  check("the message and its buttons are gone", r.data?.status === "done" && !w.messages[faq.id] && (await call("list_interfaces", {})).data.interfaces.every((i) => i.interface_id !== faq.id), r.text);
  delete w.messages[low.id];
  check("a message deleted by hand is noticed", (await call("list_interfaces", { interface_id: low.id })).data.interfaces[0].problems[0].includes("message was deleted"));
  check("and can be cleaned up", (await call("delete_interface", { interface_id: low.id })).data?.status === "done");
  const temporary = (await call("create_channels", { channels: [{ name: "temporary", kind: "text", category_id: CATEGORY }] })).data.results[0].id;
  w.event("CHANNEL_CREATE", w.server.channels.find((c) => c.id === temporary));
  const doomed = await save("in another channel", { channel_id: temporary, title: "Doomed", blocks: [{ buttons: [{ label: "x", reply: "y" }] }] }, false);
  w.server.channels = w.server.channels.filter((c) => c.id !== temporary);
  w.event("CHANNEL_DELETE", { id: temporary, guild_id: MINE, type: 0, name: "temporary" }); await new Promise((r) => setTimeout(r, 200));
  check("a deleted channel is noticed", (await call("list_interfaces", {})).data.interfaces.find((i) => i.interface_id === doomed.id).problems[0].includes("channel was deleted"));
  r = await call("delete_interface", { interface_id: doomed.id });
  check("and does not get in the way", r.data?.status === "done" && (await call("list_interfaces", {})).data.interfaces.every((i) => i.interface_id !== doomed.id), r.text);

  console.log("Restart");
  let stopped;
  const reached = new Promise((ok) => (stopped = ok));
  w.hook = (c) => { if (c.method === "POST" && c.path.endsWith("/messages")) { setTimeout(stopped, 50); return "silent"; } };
  const pending = call("save_interface", { channel_id: TEXT, title: "Crash", blocks: [{ buttons: [{ label: "x", reply: "Still here." }] }] }).catch(() => {});
  await reached; await w.stop(); await pending; w.hook = null;
  await w.start();
  const crashed = () => Object.values(w.messages).filter((m) => JSON.stringify(m.components ?? "").includes("## Crash"));
  await until("the plan ends", async () => (await call("list_interfaces", {})).data?.interfaces.some((i) => i.title === "Crash"));
  check("an interface posted during a crash is there once and works", crashed().length === 1 && (await w.click(BOSS, crashed()[0].id, controls(crashed()[0]).x.custom_id)).text === "Still here.");
  check("earlier ones work as well", (await w.click(BOSS, main.id, now.Help.custom_id)).text === "New answer");

  console.log("Limits");
  const quick = await Promise.all(Array.from({ length: 15 }, () => w.click(MOD, main.id, now.Help.custom_id)));
  check("rapid clicking is slowed down", quick.some((q) => q.text === "New answer") && quick.some((q) => q.text.includes("a bit fast")));
  await w.slash("forget", OWNER, "8", [{ name: "confirm", value: true }]);
  check("forgetting a server ends its interfaces", (await w.click(BOSS, main.id, now.Help.custom_id)).text.includes("no longer active"));
});
