// Forms, staff decisions and tickets: asking, deciding, closing, and what must never work.
import { run, check, until, bit, MINE, THEIRS, TEXT, HIDDEN, NEWS, FORUM, OWNER, MOD, GUEST, BOSS, MOD_ROLE, LOW_ROLE, BOSS_ROLE } from "./harness.mjs";

const PRIVATE = 64;

await run("Forms and tickets", async (w) => {
  const staffRoom = w.server.channels.find((c) => c.id === HIDDEN);
  await w.start();
  const owner = await w.login();
  const call = (name, args) => w.tool(owner, name, { server_id: MINE, ...args });
  // This file clicks more than people do. The limit itself is tested in interfaces.test.mjs.
  const click = w.click.bind(w);
  w.click = async (...args) => { for (;;) { const r = await click(...args); if (!r.text?.includes("a bit fast")) return r; await pause(2000); } };
  const pause = (ms = 200) => new Promise((r) => setTimeout(r, ms));
  const refused = async (name, block, expect) => {
    const before = w.writes().length, r = await call("save_interface", { channel_id: TEXT, title: "x", blocks: [block] });
    check(name, r.error && r.text.includes(expect) && w.writes().length === before, r.text);
  };
  const save = async (name, args, approval) => {
    const preview = (await call("preview_changes", { changes: [{ tool: "save_interface", arguments: args }] })).text;
    const r = await call("save_interface", args);
    check(`${name} ${approval ? "waits for approval" : "needs no approval"}`, r.data?.status === (approval ? "needs_approval" : "done"), r.text);
    if (approval) { const page = (await w.decide(r.data.approval_url)).html; check(`${name}: approved`, page.includes("All changes were made"), page); }
    const job = approval ? (await w.tool(owner, "get_job", { plan_id: r.data.plan_id })).data : r.data;
    return { message: w.messages[args.interface_id ?? job.results.at(-1).id], preview };
  };
  const controls = (message) => {
    const found = {}, look = (part) => { if (part?.custom_id) found[part.label ?? part.placeholder] = part.custom_id; for (const p of [...(part?.components ?? []), part?.accessory].filter(Boolean)) look(p); };
    (message.components ?? []).forEach(look);
    return found;
  };
  const has = (user, role) => w.server.members[user].includes(role);
  const roleWrites = () => w.calls.filter((c) => /\/members\/\d+\/roles\//.test(c.path) && c.method !== "GET").length;
  const newest = (channel) => Object.values(w.messages).findLast((m) => m.channel_id === channel);
  const count = (channel) => Object.values(w.messages).filter((m) => m.channel_id === channel).length;
  const threads = () => w.server.channels.filter((c) => c.type === 12);
  const changeRole = async (id, change) => { Object.assign(w.roleById(id), change); w.event("GUILD_ROLE_UPDATE", { guild_id: MINE, role: w.roleById(id) }); await pause(); };

  console.log("Bad designs");
  const ask = [{ label: "Why?" }], button = (more) => ({ buttons: [{ label: "Go", ...more }] });
  await refused("staff who cannot see the answers", button({ form: { questions: ask, channel_id: HIDDEN, staff_role_ids: [MOD_ROLE] } }), "cannot see");
  staffRoom.permission_overwrites.push({ id: MOD_ROLE, type: 0, allow: "1024", deny: "0" });
  w.event("CHANNEL_UPDATE", staffRoom); await pause();
  await refused("no place for the answers", button({ form: { questions: ask } }), "channel_id");
  await refused("no questions", button({ form: { channel_id: HIDDEN } }), "1 to 5");
  await refused("six questions", button({ form: { channel_id: HIDDEN, questions: Array(6).fill(ask[0]) } }), "1 to 5");
  await refused("a question that is too long", button({ form: { channel_id: HIDDEN, questions: [{ label: "a".repeat(46) }] } }), "45");
  await refused("answers that would not fit", button({ form: { channel_id: HIDDEN, questions: [{ label: "a", several: true, options: Array.from({ length: 11 }, (_, i) => "o" + i) }] } }), "at most 10");
  await refused("roles without anyone to accept", button({ form: { channel_id: HIDDEN, questions: ask, accept_role_ids: [LOW_ROLE] } }), "staff_role_ids");
  await refused("everyone as staff", button({ form: { channel_id: HIDDEN, questions: ask, staff_role_ids: [MINE] } }), "Choose a role");
  await refused("a form that gives a powerful role", button({ form: { channel_id: HIDDEN, questions: ask, staff_role_ids: [MOD_ROLE], accept_role_ids: [MOD_ROLE] } }), "never gives");
  await refused("a form and roles in one button", button({ role_ids: [LOW_ROLE], form: { channel_id: HIDDEN, questions: ask } }), "accept_role_ids");
  await refused("answers to a forum", button({ form: { channel_id: FORUM, questions: ask } }), "cannot be posted there");
  await refused("a link that also asks", button({ url: "https://example.com", ticket: { staff_role_ids: [MOD_ROLE] } }), "only opens it");
  await refused("a ticket without staff", button({ ticket: {} }), "staff_role_ids");
  await refused("tickets where threads cannot be private", button({ ticket: { channel_id: NEWS, staff_role_ids: [MOD_ROLE] } }), "text channels");
  await refused("a ticket whose form goes elsewhere", button({ ticket: { staff_role_ids: [MOD_ROLE] }, form: { questions: ask, channel_id: HIDDEN } }), "go into the ticket");

  console.log("A form");
  const feedback = await save("feedback", { channel_id: TEXT, title: "Feedback", blocks: [button({ form: { title: "Your feedback", channel_id: HIDDEN, notify_role_ids: [MOD_ROLE], questions: [{ label: "What?", long: true, help: "Be honest" }, { label: "Which?", options: ["Bot", "Plugin", "App"], several: true, optional: true }] } })] }, false);
  let id = controls(feedback.message).Go, r = await w.click(GUEST, feedback.message.id, id);
  const parts = r.data.components;
  check("the button opens a pop-up", r.type === 9 && r.data.title === "Your feedback" && parts.length === 2 && parts.every((p) => p.type === 18 && p.label.length <= 45), r);
  check("with the right fields", parts[0].component.style === 2 && parts[0].component.required && parts[0].description === "Be honest" && parts[1].component.type === 3 && parts[1].component.max_values === 3 && parts[1].component.min_values === 0 && !parts[1].component.required, parts);
  r = await w.click(GUEST, feedback.message.id, r.custom_id, { submit: { q0: "Great [docs](https://evil.example) @everyone", q1: ["0", "2"] } });
  let card = newest(HIDDEN);
  check("the answers arrive", r.type === 5 && r.flags === PRIVATE && r.text.includes("Sent") && card.embeds[0].fields[0].name === "What?" && card.embeds[0].fields[1].value === "Bot\nApp" && card.embeds[0].description.includes(GUEST), { r, card });
  check("they notify only the chosen role", card.content === `<@&${MOD_ROLE}>` && !card.allowed_mentions.parse.length && card.allowed_mentions.roles.join() === MOD_ROLE);
  check("a link cannot hide its address", !card.embeds[0].fields[0].value.includes("]("));
  check("without a decision there are no buttons", !card.components && (await w.click(GUEST, feedback.message.id, id)).type === 9);

  console.log("A decision");
  const design = { channel_id: TEXT, title: "Apply", blocks: [button({ reply: "We will look at it.", form: { questions: [{ label: "Why?" }], channel_id: HIDDEN, staff_role_ids: [MOD_ROLE], accept_role_ids: [LOW_ROLE] } })] };
  const apply = await save("applications", design, true);
  check("the preview says who gives what", ['\\"Mods\\" can give members \\"Low\\" by accepting', "answers go to", "accepted members get"].every((t) => apply.preview.includes(t)), apply.preview);
  const main = apply.message; id = controls(main).Go;
  const send = async (user, text = "Because") => { const open = await w.click(user, main.id, id); return w.click(user, main.id, open.custom_id, { submit: { q0: text } }); };
  check("sending answers with the chosen text", (await send(BOSS)).text === "We will look at it.");
  card = newest(HIDDEN);
  let { Accept, Decline } = controls(card);
  r = await w.click(BOSS, main.id, id);
  check("a second one has to wait", r.type === 4 && r.flags === PRIVATE && r.text.includes("not decided"), r);
  const before = count(HIDDEN);
  check("also when the pop-up was still open", (await w.click(BOSS, main.id, `${id}:${main.id}:0`, { submit: { q0: "again" } })).text.includes("not decided") && count(HIDDEN) === before);
  let writes = roleWrites();
  r = await w.click(GUEST, card.id, Accept);
  check("others cannot decide", r.type === 4 && r.text.includes("Only") && roleWrites() === writes, r);
  w.server.members[BOSS].push(MOD_ROLE);
  check("nobody decides about themselves", (await w.click(BOSS, card.id, Accept)).text.includes("Someone else"));
  w.server.members[BOSS] = w.server.members[BOSS].filter((x) => x !== MOD_ROLE);
  check("a button on another message does nothing", (await w.click(MOD, feedback.message.id, Accept)).text.includes("no longer active") && (await w.click(MOD, "1", Accept)).text.includes("no longer active"));
  check("nor in another server", (await w.click(MOD, card.id, Accept, { guild: THEIRS })).text.includes("no longer active"));
  check("nor a made-up action", (await w.click(MOD, card.id, Accept.replace("accept", "close"))).text.includes("no longer active") && (await w.click(MOD, card.id, "gwr:x:accept")).text.includes("does not work here"));
  check("a changed decision is refused", (await w.click(MOD, card.id, Accept, { tamper: true })).status === 401);
  check("none of them gave a role", roleWrites() === writes && !has(BOSS, LOW_ROLE));

  await changeRole(LOW_ROLE, { permissions: String(bit(2)) });
  r = await w.click(MOD, card.id, Accept);
  check("a role that became powerful is not given", r.text.includes("BAN_MEMBERS") && r.data.flags === PRIVATE && !has(BOSS, LOW_ROLE) && controls(card).Accept, r);
  await changeRole(LOW_ROLE, { permissions: "0" });
  r = await w.click(MOD, card.id, Accept);
  check("accepting works after that is fixed, and gives the role", r.type === 6 && has(BOSS, LOW_ROLE) && w.last("PUT", "/roles/").reason.includes(`Accepted by ${MOD}`), r);
  check("the message shows the decision and keeps the answers", card.components.length === 0 && card.embeds[0].fields.length === 2 && card.embeds[0].fields[1].value.includes(`Accepted by <@${MOD}>`) && card.embeds[0].fields[0].value === "Because", card);
  check("it cannot be decided twice", (await w.click(MOD, card.id, Decline)).text.includes("already decided"));
  r = await w.click(BOSS, main.id, id);
  check("the member sees the result", r.type === 4 && r.flags === PRIVATE && r.text.includes("accepted") && r.menu.label === "Send another", r);
  check("and can send another", (await w.click(BOSS, "1", r.menu.custom_id)).type === 9);

  await send(GUEST, "Please");
  card = newest(HIDDEN); ({ Accept, Decline } = controls(card));
  r = await w.click(MOD, card.id, Decline);
  check("declining asks for a reason", r.type === 9 && r.data.components[0].component.required === false, r);
  r = await w.click(MOD, card.id, r.custom_id, { submit: { q0: "Too **early**" } });
  check("the reason is shown to staff", r.type === 6 && card.embeds[0].fields.at(-1).value.includes("Too **early**") && card.embeds[0].fields.at(-1).value.includes("Declined"), card);
  r = await w.click(GUEST, main.id, id);
  check("and to the member", r.text.includes("declined") && r.text.includes("Too **early**"), r);

  const twice = await w.click(GUEST, main.id, r.menu.custom_id);
  const both = await Promise.all([1, 2].map(() => w.click(GUEST, main.id, twice.custom_id, { submit: { q0: "Double" } })));
  check("a double click sends one", both.filter((b) => b.text === "We will look at it.").length === 1 && Object.values(w.messages).filter((m) => m.embeds?.[0]?.fields?.[0]?.value === "Double").length === 1, both.map((b) => b.text));
  card = newest(HIDDEN); ({ Accept, Decline } = controls(card));
  const [one, two] = await Promise.all([w.click(MOD, card.id, Accept), w.click(OWNER, card.id, Accept, { permissions: "8" })]);
  check("two staff members cannot both decide", [one, two].filter((x) => x.type === 6).length === 1 && [one, two].filter((x) => x.text?.includes("already decided")).length === 1, { one, two });
  await send(OWNER, "Deleted by hand");
  delete w.messages[newest(HIDDEN).id];
  check("after staff deleted a request, a new one can be sent", (await w.click(OWNER, main.id, id)).type === 9);

  console.log("Changing it");
  const changed = structuredClone(design.blocks);
  changed[0].buttons[0].form.questions[0].label = "Why you?";
  await save("other questions", { interface_id: main.id, title: "Apply", blocks: changed }, false);
  check("an outdated pop-up is refused", (await w.click(OWNER, main.id, `${id}:${main.id}:0`, { submit: { q0: "x" } })).text.includes("just changed"));
  changed[0].buttons[0].form.staff_role_ids = [BOSS_ROLE];
  staffRoom.permission_overwrites.push({ id: BOSS_ROLE, type: 0, allow: "1024", deny: "0" });
  w.event("CHANNEL_UPDATE", staffRoom); await pause();
  await save("other people who give the role", { interface_id: main.id, title: "Apply", blocks: changed }, true);
  const read = (await call("list_interfaces", { interface_id: main.id })).data.interfaces[0];
  check("the form can be read back", read.design.blocks[0].buttons[0].form.questions[0].label === "Why you?" && !read.problems, read);

  console.log("Tickets");
  const help = { channel_id: TEXT, title: "Help", blocks: [
    button({ ticket: { staff_role_ids: [MOD_ROLE], text: "Hello! Tell us more." } }),
    { menu: { label: "Product", options: [{ label: "Plugin", ticket: { staff_role_ids: [MOD_ROLE] }, form: { questions: [{ label: "Version" }] } }, { label: "Price?", reply: "Free." }] } }] };
  const desk = await save("tickets", help, false), menu = controls(desk.message).Product; id = controls(desk.message).Go;
  check("the preview warns when not everyone can write there", desk.preview.includes("not everyone"), desk.preview);
  r = await w.click(GUEST, desk.message.id, id);
  check("who cannot write in threads gets no ticket", r.text.includes("not allowed to write in threads") && threads().length === 0, r);
  await changeRole(MINE, { permissions: String(BigInt(w.roleById(MINE).permissions) | BigInt(bit(38))) });
  r = await w.click(GUEST, desk.message.id, id);
  let [ticket] = threads(), first = newest(ticket?.id);
  check("a private thread opens", r.type === 5 && r.flags === PRIVATE && r.text.includes(`<#${ticket.id}>`) && ticket.parent_id === TEXT && w.last("POST", "/threads").json.invitable === false, r);
  check("the member is added and staff are notified", w.last("PUT", "/thread-members/").path.endsWith(GUEST) && first.content.includes(`<@&${MOD_ROLE}>`) && first.content.includes("Tell us more") && first.allowed_mentions.roles.join() === MOD_ROLE && !first.allowed_mentions.parse.length, first);
  r = await w.click(GUEST, desk.message.id, id);
  check("a second click leads to the same ticket", r.type === 4 && r.text.includes(ticket.id) && threads().length === 1, r);
  const Close = controls(first)["Close ticket"];
  check("strangers cannot close it", (await w.click(BOSS, first.id, Close)).text.includes("Only the staff"));
  r = await w.click(GUEST, first.id, Close);
  check("the member can, and everyone in it sees that", r.type === 4 && !r.flags && r.text.includes(`Closed by <@${GUEST}>`), r);
  await until("the ticket is locked", () => ticket.thread_metadata.locked && ticket.thread_metadata.archived);
  check("closing twice does nothing", (await w.click(MOD, first.id, Close)).text.includes("already closed"));

  r = await w.click(OWNER, desk.message.id, menu, { values: ["0"] });
  check("a menu option can ask first", r.type === 9 && r.data.components[0].label === "Version", r);
  r = await w.click(OWNER, desk.message.id, r.custom_id, { submit: { q0: "1.2" } });
  ticket = threads().at(-1); first = newest(ticket.id);
  check("the answers are in the ticket", first.embeds[0].fields[0].value === "1.2" && ticket.name.startsWith("Plugin"), first);
  check("other options still answer", (await w.click(OWNER, desk.message.id, menu, { values: ["1"] })).text === "Free.");
  w.server.channels = w.server.channels.filter((c) => c !== ticket);
  check("a ticket deleted by hand can be opened again", (await w.click(OWNER, desk.message.id, menu, { values: ["0"] })).type === 9);

  console.log("Claiming and deleting");
  await changeRole(LOW_ROLE, { permissions: "0" });
  r = await w.click(OWNER, desk.message.id, id);
  ticket = threads().at(-1); first = newest(ticket.id);
  const answered = first.embeds[0].fields.length;
  check("a ticket can be claimed, closed and deleted", ["Claim", "Close ticket", "Delete"].every((b) => controls(first)[b]) && first.components[0].components.length === 3, first);
  const { Claim, Delete } = controls(first);
  for (const [what, button] of [["claim", Claim], ["delete", Delete]]) check(`other members cannot ${what} it`, (await w.click(GUEST, first.id, button)).text.includes("Only <@&"));
  w.server.members[OWNER].push(MOD_ROLE);
  check("staff cannot claim or delete their own", (await w.click(OWNER, first.id, Claim)).text.includes("Someone else") && (await w.click(OWNER, first.id, Delete)).text.includes("Someone else"));
  const race = await Promise.all([w.click(MOD, first.id, Claim), w.click(BOSS, first.id, Claim, { permissions: "8" })]);
  const winner = race[0].type === 7 ? MOD : BOSS;
  check("only one staff member gets it", race.filter((x) => x.type === 7).length === 1 && race.filter((x) => x.type === 4 && x.flags === PRIVATE).length === 1, race);
  check("the ticket shows who helps", first.embeds[0].fields.at(-1).value === `<@${winner}>` && first.embeds[0].fields.length === answered + 1 && first.embeds[0].description.includes(OWNER) && controls(first).Release && !controls(first).Claim, first);
  await until("the member is told", () => Object.values(w.answers).some((a) => a.content?.includes(`<@${winner}> will help you`) && a.allowed_mentions.users.join() === OWNER && !a.flags));
  const { Release } = controls(first);
  check("an old claim button changes nothing", (await w.click(MOD, first.id, Claim)).text.includes("already claimed"));
  if (winner === BOSS) check("others cannot release it", (await w.click(MOD, first.id, Release)).text.includes("can release this"));
  else check("others cannot release it", (await w.click(GUEST, first.id, Release)).text.includes("Only <@&"));
  r = await w.click(winner, first.id, Release, { permissions: winner === BOSS ? "8" : "0" });
  check("the same person can release it", r.type === 7 && controls(first).Claim && first.embeds[0].fields.length === answered, first);

  const gone = () => !threads().includes(ticket), deletes = () => w.calls.filter((c) => c.method === "DELETE" && c.path === `/channels/${ticket.id}`).length;
  r = await w.click(MOD, first.id, Delete);
  const sure = r.menu.custom_id;
  check("deleting asks first", r.type === 4 && r.flags === PRIVATE && r.text.includes("cannot be undone") && r.menu.label === "Delete for good" && !gone(), r);
  check("the confirmation works for staff only, and only in that ticket", (await w.click(GUEST, "1", sure, { channel: ticket.id })).text.includes("Only <@&") && (await w.click(MOD, "1", sure, { channel: TEXT })).text.includes("no longer active") && (await w.click(MOD, "1", sure)).text.includes("no longer active") && deletes() === 0);
  w.hook = (c) => (c.method === "DELETE" && c.path === `/channels/${ticket.id}` ? { status: 403, body: { message: "Missing Permissions", code: 50013 } } : undefined);
  await w.click(MOD, "1", sure, { channel: ticket.id });
  await until("staff hear that deleting failed", () => Object.values(w.answers).some((a) => a.content?.includes("did not let me delete")));
  w.hook = null;
  await w.click(MOD, first.id, controls(first)["Close ticket"]);
  await until("it is closed", () => ticket.thread_metadata.locked);
  check("a closed ticket cannot be claimed", (await w.click(MOD, first.id, Claim)).text.includes("already closed"));
  r = await w.click(MOD, "1", (await w.click(MOD, first.id, Delete)).menu.custom_id, { channel: ticket.id });
  await until("the ticket is gone", gone);
  check("but deleted, and Discord's audit log says by whom", r.type === 7 && w.last("DELETE", ticket.id).reason === `Ticket deleted by ${MOD}`, r);
  check("deleting twice does nothing", (await w.click(MOD, "1", sure, { channel: ticket.id })).text.includes("faster"));
  check("then the member can open a new one", (await w.click(OWNER, desk.message.id, id)).text.includes("<#"));

  console.log("Discord refuses");
  const open = threads().length;
  w.hook = (c) => (c.method === "PUT" && c.path.includes("/thread-members/") ? { status: 403, body: { message: "Missing Access", code: 50001 } } : undefined);
  r = await w.click(BOSS, desk.message.id, id);
  check("an unfinished ticket is removed", r.text.includes("did not accept") && threads().length === open, r);
  w.hook = null;
  r = await w.click(BOSS, desk.message.id, id);
  check("and can be tried again", r.text.includes("<#") && threads().length === open + 1, r);
  ticket = threads().at(-1); first = newest(ticket.id);
  w.hook = (c) => (c.method === "PATCH" && c.path === `/channels/${ticket.id}` ? { status: 403, body: { message: "Missing Permissions", code: 50013 } } : undefined);
  await w.click(MOD, first.id, controls(first)["Close ticket"]);
  await until("staff hear that closing failed", () => Object.values(w.answers).some((a) => a.content?.includes("did not let me close")));
  w.hook = null;
  r = await w.click(MOD, first.id, controls(first)["Close ticket"]);
  check("it can then be closed again", r.text.includes("Closed by"), r);

  console.log("Problems and limits");
  const roles = w.server.channels.find((c) => c.id === TEXT);
  const kept = roles.permission_overwrites;
  roles.permission_overwrites = [...kept, { id: "700000000000000001", type: 0, allow: "0", deny: String(bit(34)) }];
  w.event("CHANNEL_UPDATE", roles); await pause();
  const listed = (await call("list_interfaces", {})).data.interfaces.find((i) => i.interface_id === desk.message.id);
  check("a missing permission is reported", listed.problems?.[0].includes("MANAGE_THREADS"), listed);
  roles.permission_overwrites = kept; w.event("CHANNEL_UPDATE", roles); await pause();
  await w.slash("interfaces", OWNER, "8", [{ name: "allow", value: false }]);
  const total = w.writes().length;
  check("switched off, nothing can be sent or decided", (await w.click(OWNER, desk.message.id, id)).text.includes("switched this off") && (await w.click(OWNER, first.id, controls(first)["Close ticket"], { permissions: "8" })).text.includes("switched this off") && w.writes().length === total);
  await w.slash("interfaces", OWNER, "8", [{ name: "allow", value: true }]);
  const form = (await w.click(OWNER, feedback.message.id, controls(feedback.message).Go)).custom_id, sent = [];
  for (let i = 0; i < 6; i++) sent.push((await w.click(OWNER, feedback.message.id, form, { submit: { q0: "spam " + i } })).text);
  check("sending many forms is slowed down", sent[0].includes("Sent") && sent.at(-1).includes("several of these"), sent);
  check("answers are not in the log", w.logIsClean("Because", "Too **early**", "Great"));

  console.log("Restart and forgetting");
  await w.stop(); await w.start();
  r = await w.click(BOSS, main.id, controls(main).Go);
  check("decisions survive a restart", r.text?.includes("accepted"), r);
  await w.slash("forget", OWNER, "8", [{ name: "confirm", value: true }]);
  check("forgetting a server ends its requests", (await w.click(MOD, first.id, controls(first)["Close ticket"])).text.includes("no longer active"));
});
