// The web panel: changing connections and access in a browser, and attempts to misuse it.
import { run, check, until, OWNER, OTHER, MOD, GUEST, BOSS, BOT, MINE, THEIRS, EMPTY, TEXT, NEWS, LOW_ROLE, BOSS_ROLE } from "./harness.mjs";

await run("Panel", async (w) => {
  w.reading = false;
  await w.start();
  const server = "/servers/" + MINE, tools = async (t) => (await w.rpc(t, "tools/list")).json.result.tools.map((x) => x.name);
  const can = async (t, id = MINE) => !(await w.tool(t, "get_server_overview", { server_id: id })).error;
  const app = await w.login(OWNER);

  console.log("Signing in");
  const out = await fetch(w.base + "/panel"), outHtml = await out.text();
  check("without a sign-in there is only a button", outHtml.includes("/panel/login") && !outHtml.includes("Server</b>") && !outHtml.includes("&lt;b&gt;"));
  const me = await w.panel();
  check("Discord is only asked who the user is", me.to.searchParams.get("scope") === "identify" && me.landed === "/panel");
  check("the cookie is kept from scripts and other sites", /HttpOnly; SameSite=Lax/.test(me.setCookie));
  const home = await me.get("/servers"), links = await me.get("/connections");
  check("it lists the user's own servers only", home.html.includes("My &lt;b&gt;Server") && !home.html.includes("Their Server"));
  check("names cannot add markup", links.html.includes("Test &lt;script&gt;") && ![home, links].some((p) => /<script>|<b>Server/.test(p.html)), links.html);
  check("other sites cannot embed it, and it is not cached", home.headers.get("content-security-policy").includes("frame-ancestors 'none'") && home.headers.get("x-frame-options") === "DENY" && home.headers.get("cache-control") === "no-store");
  check("an AI app's token does not open it", !(await (await fetch(w.base + "/panel", { headers: { authorization: `Bearer ${app}` } })).text()).includes("Connections"));

  const start = await fetch(w.base + "/"), startHtml = await start.text(), policy = (r) => r.headers.get("content-security-policy");
  const parts = [...startHtml.matchAll(/(?:href|src)='?(\/web\/[^ '>?]+)/g)].map((m) => m[1]).concat("/web/dash.js", "/web/dm-mono.woff2", "/web/mark.svg", "/web/banner.png");
  check("every style, font and picture is there", parts.length > 6 && (await Promise.all(parts.map((p) => fetch(w.base + p)))).every((r) => r.ok) && (await fetch(w.base + "/web/../Cargo.toml")).status === 404 && (await fetch(w.base + "/web/x")).status === 404);
  check("pages run no scripts but our own", [start, home].every((r) => /script-src 'self';/.test(policy(r))) && !/script-src/.test(policy(out)) && !/unsafe/.test(policy(start) + policy(home)));
  check("no page relies on styles that this forbids", ![startHtml, outHtml, home.html, (await me.get(server)).html].some((h) => / style=|<style/.test(h)));

  console.log("Your apps");
  const connection = await me.connection(), one = "/connections/" + connection, all = [["scope", "config:write"], ["scope", "moderation:write"], ["scope", "messages:write"]];
  const save = (values, who = me, id = connection, extra) => who.post("/connections/" + id, [["action", "save"], ...values], extra);
  check("a server that the bot just joined is not open to the app", !(await can(app, EMPTY)));
  w.guilds[EMPTY] = { name: "New place", owner_id: OWNER, features: [], members: { [BOT]: [], [OWNER]: [] }, roles: [{ ...w.server.roles[0], id: EMPTY }], channels: [] };
  const shard = Number(BigInt(EMPTY) >> 22n) % 2;
  w.sockets.findLast((s) => s.shard === shard).event("GUILD_CREATE", { ...w.guild(EMPTY), channels: [], threads: [], members: [], presences: [], voice_states: [], stage_instances: [], guild_scheduled_events: [], joined_at: "2026-01-01T00:00:00.000000+00:00", large: false, member_count: 2, unavailable: false });
  await until("the panel shows the new server", async () => (await me.get("/servers")).html.includes("New place"));
  check("the panel says that no app uses it yet", (await me.get("/servers")).html.includes(`href='/panel${one}'>not used by a connection yet`));
  check("it is still not open by itself", !(await can(app, EMPTY)));
  let r = await save([["server", MINE], ["server", EMPTY], ...all]);
  check("ticking it works at once, with the same connection", r.to === `/panel${one}?done=saved` && (await can(app, EMPTY)) && (await can(app)), r);
  check("the page confirms it", (await me.get(one + "?done=saved")).html.includes("right away") && !(await me.get(one + "?done=<b>x")).html.includes("<b>x"));
  await save([["server", EMPTY], ...all]);
  check("unticking a server closes it at once", !(await can(app)) && (await can(app, EMPTY)));
  await save([["server", MINE], ["scope", "moderation:write"]]);
  let list = await tools(app);
  check("permissions change at once", list.includes("ban_members") && !list.includes("create_channels") && !list.includes("send_message"));
  const denied = await w.tool(app, "create_channels", { server_id: MINE, channels: [{ name: "x", kind: "text" }] });
  check("a refused app is told about the panel", denied.error && denied.text.includes("/panel"), denied.text);
  await save([["server", MINE], ...all, ["scope", "messages:read"], ["scope", "admin"]]);
  list = await tools(app);
  check("only offered permissions can be added", list.includes("create_channels") && !list.includes("read_messages") && !(await me.get(one)).html.includes("messages:read"));
  await save([["server", MINE], ...all, ["label", "  My <i>laptop</i>\u0007 "]]);
  let named = await me.get("/connections");
  check("a connection can be renamed", named.html.includes("<h2>My &lt;i&gt;laptop&lt;/i&gt;</h2>") && named.html.includes("Test &lt;script&gt;, last used") && (await me.get(one)).html.includes("value='My &lt;i&gt;laptop&lt;/i&gt;'"), named.html);
  await save([["server", MINE], ...all]);
  check("saving without a name keeps it", (await me.get("/connections")).html.includes("laptop"));
  await save([["server", MINE], ...all, ["label", ""]]);
  check("an empty name brings back the app's own", !(await me.get("/connections")).html.includes("laptop"));

  console.log("Break-in attempts");
  const other = await w.panel(OTHER), otherApp = await w.login(OTHER), otherConnection = await other.connection();
  check("other people see their own things", (await other.get("/servers")).html.includes("Their Server") && !(await other.get("/servers")).html.includes("My &lt;b&gt;") && otherConnection !== connection);
  check("a stranger's server cannot be ticked", (await save([["server", MINE], ["server", THEIRS], ...all])).status === 403 && !(await can(app, THEIRS)));
  check("nor by its stranger", (await save([["server", MINE]], other, otherConnection)).status === 403 && !(await can(otherApp)));
  check("someone else's app cannot be opened", (await other.get(one)).status === 403 && !(await other.get(one)).html.includes("Test &lt;"));
  check("or changed", (await save([["server", THEIRS]], other, connection)).status === 403 && (await can(app)) && !(await can(app, THEIRS)));
  check("or disconnected", (await other.post(one, { action: "disconnect" })).status === 403 && (await can(app)));
  check("a form from another site is refused", (await save([], me, connection, { csrf: "x" })).status === 403 && (await save([], me, connection, { csrf: "" })).status === 403 && (await can(app)));
  check("so is one with another person's form token", (await save([], me, connection, { csrf: other.csrf })).status === 403);
  check("and one without a sign-in", (await save([], me, connection, { cookie: "" })).status === 403 && (await can(app)));
  await me.get(`${server}?action=pause&csrf=${me.csrf}`);
  check("links alone change nothing", await can(app));
  const closed = await other.get(server), unknown = await other.get("/servers/99999999999999999");
  check("a stranger cannot open a server's page, or learn that the bot is there", closed.status === 403 && closed.html === unknown.html && !closed.html.includes("My "));
  for (const part of ["apps", "history", "settings"])
    check(`or its page: ${part}`, (await other.get(`${server}/${part}`)).html === closed.html);
  for (const action of ["pause", "give", "remove", "forget"])
    check(`or use it: ${action}`, (await other.post(server, { action, member: OTHER, may: "config", ends: "", confirm: "yes" })).status === 403);
  check("nothing changed", (await can(app)) && !(await w.slash("access", OWNER, "8")).text.includes(OTHER));

  console.log("People with access");
  let page = await me.get(server);
  check("nobody else has access at first", page.html.includes("Nobody besides you"));
  page = await me.get(server + "?find=user3");
  const listed = (page, id) => page.html.includes(`name=member value='${id}'`);
  check("members can be searched by name", listed(page, MOD) && !listed(page, GUEST));
  check("and by ID", listed(await me.get(`${server}?find=${GUEST}`), GUEST));
  check("without the member list there is no role filter", !page.html.includes("name=role") && page.html.includes("not available for this server yet"));
  check("a search cannot add markup", !(await me.get(server + "?find=" + encodeURIComponent("'><script>x"))).html.includes("<script>"));
  const mays = { viewer: [], builder: ["config", "messages"], moderator: ["moderation", "messages"], full: ["config", "moderation", "messages"] };
  const give = (member, level, ends = "", who = me) => who.post(server, [["action", "give"], ["ends", ends], ...[member].flat().map((m) => ["member", m]), ...(mays[level] ?? [level]).map((p) => ["may", p])]);
  check("access can be given", (await give(MOD, "builder", "7")).to === `/panel${server}?done=given`);
  const until7 = new Date(Date.now() + 7 * 86400e3).toISOString().slice(0, 10);
  page = await me.get(server);
  check("it shows with name, level and end", page.html.includes("<b>user3</b>") && page.html.includes("data-may='config messages' data-until=1") && page.html.includes(`Change, post until ${until7}`), page.html);
  const modPanel = await w.panel(MOD), mod = await w.login(MOD), modConnection = await modPanel.connection();
  check("that person sees the server on their panel", (await modPanel.get("/servers")).html.includes("access given by its owner: change, post") && (await can(mod)));
  check("but cannot open its page", (await modPanel.get(server)).status === 403);
  check("or give access, even to themselves", (await give(MOD, "full", "", modPanel)).status === 403 && (await give(GUEST, "full", "", modPanel)).status === 403);
  await save([], modPanel, modConnection);
  check("they can close it for their app", !(await can(mod)));
  await save([["server", MINE], ...all], modPanel, modConnection);
  check("and open it again", (await can(mod)) && (await w.tool(mod, "ban_members", { server_id: MINE, user_ids: [GUEST] })).text.includes("access level"));
  await give(MOD, "viewer", "keep");
  page = await me.get(server);
  check("changing the level can keep the end", page.html.includes("data-may='' data-until=1") && page.html.includes(`Only look until ${until7}`));
  await give(MOD, "config", "keep");
  check("one part alone can be given", (await me.get(server)).html.includes(`Change until ${until7}`) && (await w.tool(mod, "send_message", { server_id: MINE, channel_id: TEXT, content: "x" })).text.includes("access level") && (await w.slash("access", OWNER, "8")).text.includes(`<@${MOD}>: config until`));
  for (const [what, args] of Object.entries({ "a bot": [BOT, "full"], "yourself": [OWNER, "viewer"], "someone who is not a member": [OTHER, "full"], "an unknown level": [GUEST, "owner"], "an endless time": [GUEST, "full", "9999"], "a made-up ID": ["1/../2", "full"], "nobody": [[], "full"], "too many at once": [Array(26).fill(GUEST), "full"] }))
    check(`refused: ${what}`, (await give(...args)).status === 403);
  await give([MOD, GUEST], "moderator");
  page = await me.get(server + "?access=yes");
  check("several people can be given access together", page.html.split("Moderate, post<").length === 3, page.html);
  check("a problem with one of them is reported", (await give([MOD, BOT], "viewer")).html.includes("saved for the first 1 "));
  await me.post(server, { action: "remove", member: GUEST });

  // As if the Server Members Intent were switched on; the refusal before is remembered for a while.
  w.mayListMembers = true;
  w.people = { [BOSS]: { username: "bigboss", nick: "Big <i>Boss</i>", avatar: "a_0123abc" } };
  await w.stop();
  await w.start();
  const names = async (query) => { const { html } = await me.get(server + query); return [...html.matchAll(/data-name='([^']+)'/g)].map((m) => m[1]).join(); };
  check("with the member list, everybody but bots and the owner is shown, people with access first", (await names("")) === "user3,bigboss,user4", await names(""));
  page = await me.get(server);
  check("with picture and escaped display name", page.html.includes(`https://cdn.discordapp.com/avatars/${BOSS}/a_0123abc.webp`) && page.html.includes("<b>Big &lt;i&gt;Boss&lt;/i&gt;</b>") && !page.html.includes("<i>Boss"));
  check("roles can be chosen, with the number of members", page.html.includes(`<option value='${LOW_ROLE}'>`) && /<option value='\d+'>[^<]+ \(1\)<\/option>/.test(page.html), page.html);
  check("filtering by role works", (await names("?role=" + LOW_ROLE)) === "user4" && (await names("?role=" + BOSS_ROLE)) === "bigboss");
  check("also with a name, or only people with access", (await names(`?role=${LOW_ROLE}&find=boss`)) === "" && (await names("?find=BOSS")) === "bigboss" && (await names("?access=yes")) === "user3" && (await names("?role=x%27")) === "user3,bigboss,user4");
  const asked = w.count("GET", "/members?");
  await names(""); await names("?find=u");
  check("the list is not read again for every filter", w.count("GET", "/members?") === asked);
  check("removing works at once", (await me.post(server, { action: "remove", member: MOD })).to.endsWith("removed") && !(await can(mod)));
  check("and that person cannot tick the server again", (await save([], modPanel, modConnection)).status === 303 && (await save([["server", MINE]], modPanel, modConnection)).status === 403);

  console.log("Pause and approvals");
  await me.post(server, { action: "pause" });
  check("pausing stops the app", !(await can(app)) && (await me.get("/servers")).html.includes(">paused<") && (await me.get(server)).html.includes("AI access to this server is paused"));
  await me.post(server, { action: "resume" });
  check("resuming lets it continue", await can(app));
  const plan = (await w.tool(app, "delete_channels", { server_id: MINE, channel_ids: [NEWS] })).data;
  const link = "/approve/" + plan.plan_id;
  check("a waiting change is listed with its approval page", (await me.get("/reviews")).html.includes(`href='${link}'`) && !(await other.get("/reviews")).html.includes(link));
  check("every tab shows that something waits, and the panel opens there", (await me.get("/servers")).html.includes("<span class=count>1<") && (await fetch(w.base + "/panel", { redirect: "manual", headers: { cookie: me.cookie } })).headers.get("location") === "/panel/reviews");
  const opened = await fetch(w.base + link, { headers: { cookie: me.cookie } }), review = await opened.text();
  check("which opens without another sign-in", review.includes("Approve these changes?"));
  check("and runs no scripts", !/script-src/.test(policy(opened)) && !review.includes("<script"));
  await fetch(w.base + link, { method: "POST", redirect: "manual", headers: { cookie: me.cookie }, body: new URLSearchParams({ csrf: me.csrf, action: "approve" }) });
  await until("the change is made", () => w.count("DELETE", `/channels/${NEWS}`) === 1);
  await until("it moves to the decisions", async () => /Your decisions.*<span class=tag>done/s.test((await me.get("/reviews")).html));
  check("and no longer waits", !(await me.get("/reviews")).html.includes("Review changes") && !(await me.get("/servers")).html.includes("class=count"));
  page = await me.get(server + "/history");
  for (const text of ["Paused AI access", "Gave user3 builder access until", "Gave user3 config access until", "Removed the access of user3", "Let the app Test &lt;script&gt; manage this server", "Delete the channel"])
    check(`the history shows: ${text}`, page.html.includes(text), page.html.slice(page.html.indexOf("latest 50")));
  check("apps that use the server are listed", (await me.get(server + "/apps")).html.includes("Test &lt;script&gt;"));
  check("also in Discord", (await w.slash("log", OWNER, "8")).text.includes("Resumed AI access"));

  console.log("A new owner");
  await give(GUEST, "viewer");
  w.server.owner_id = BOSS; // Discord knows, but has not told the bot yet
  check("the old owner's changes are refused at once", (await me.post(server, { action: "pause" })).status === 403 && (await give(MOD, "full")).status === 403);
  await w.setOwner(BOSS);
  check("and the page is closed to them", (await me.get(server)).status === 403 && !(await me.get("/servers")).html.includes("My &lt;b&gt;"));
  const boss = await w.panel(BOSS);
  page = await boss.get(server);
  check("the new owner sees earlier access as suspended", page.html.includes("suspended: given by the previous owner"));
  await give(GUEST, "viewer", "", boss);
  check("and can keep it by saving", !(await boss.get(server)).html.includes("suspended"));
  await w.setOwner(OWNER);

  console.log("Ending");
  check("deleting needs the tick", (await me.post(server, { action: "forget" })).status === 403 && (await can(app)));
  check("deleting stored data closes the server for every app", (await me.post(server, { action: "forget", confirm: "yes" })).to === "/panel/servers?done=forgotten" && !(await can(app)) && (await me.get(server + "/history")).html.includes("No changes yet"));
  await save([["server", MINE], ...all]);
  check("an app can be disconnected", (await can(app)) && (await me.post(one, { action: "disconnect" })).to === "/panel/connections?done=disconnected" && (await w.rpc(app, "tools/list")).status === 401);
  check("and is gone from the panel", !(await me.connection()));
  await me.post("", { action: "sign_out" });
  check("signing out ends the sign-in, not only the cookie", (await me.get("/connections")).html.includes("/panel/login") && (await me.post(server, { action: "pause" })).status === 403);
  check("form tokens and sign-ins are not logged", w.logIsClean(me.csrf, me.cookie.split("=")[1]));
});
