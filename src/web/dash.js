// The dashboard's script. Every page also works without it.

/** Loads a page of the dashboard and returns the element with this ID, or null. */
async function load(url, id, signal) {
  const answer = await fetch(url, { signal, headers: { accept: "text/html" } });
  if (!answer.ok) throw new Error(answer.status);
  return new DOMParser().parseFromString(await answer.text(), "text/html").getElementById(id);
}

// ---------- reviews: look for new requests while the page is visible ----------

const reviews = document.getElementById("reviews");
if (reviews) {
  const timer = setInterval(async () => {
    if (document.hidden || reviews.contains(document.activeElement)) return;
    try {
      const fresh = await load("/panel/reviews", "reviews");
      if (!fresh) return clearInterval(timer); // signed out
      if (fresh.innerHTML !== reviews.innerHTML) reviews.innerHTML = fresh.innerHTML;
    } catch { /* try again next time */ }
  }, 20000);
}

// ---------- access: filter the list and choose people ----------

const people = document.getElementById("people"), filter = document.getElementById("filter"), access = document.getElementById("access");
if (people && filter && access) {
  const chosen = new Map(), who = document.getElementById("chosen"), jump = document.getElementById("jump");
  const ends = access.elements.ends, keep = ends.querySelector("[value=keep]"), boxes = () => people.querySelectorAll("input[type=checkbox]");
  const [save, remove] = access.querySelectorAll("button[name=action]");

  let inView = false;
  const show = () => {
    const list = [...chosen], count = list.length;
    who.replaceChildren();
    if (!count) who.textContent = "Choose one or more people from the list.";
    for (const [id, person] of list) {
      const chip = document.createElement("button");
      chip.type = "button";
      chip.className = "chip";
      chip.textContent = person.name;
      chip.setAttribute("aria-label", `Take ${person.name} out of the selection`);
      chip.addEventListener("click", () => { chosen.delete(id); mark(); show(); });
      who.append(chip);
      // People that the present filter hides still belong to the selection.
      if (!person.box?.isConnected) {
        const hidden = document.createElement("input");
        Object.assign(hidden, { type: "hidden", name: "member", value: id });
        who.append(hidden);
      }
    }
    save.disabled = !count;
    remove.hidden = !list.some(([, p]) => p.has);
    keep.hidden = keep.disabled = !list.some(([, p]) => p.until);
    if (keep.disabled && ends.value === "keep") ends.value = "";
    jump.hidden = !count || inView;
    jump.textContent = count === 1 ? `Set access for ${list[0][1].name}` : `Set access for ${count} people`;
  };
  /** Starts from what this person may do now. */
  const fill = (person) => {
    for (const box of access.querySelectorAll("[name=may]")) box.checked = person.may.includes(box.value);
    keep.hidden = keep.disabled = !person.until;
    ends.value = person.until ? "keep" : "";
  };
  const mark = () => {
    for (const box of boxes()) {
      box.checked = chosen.has(box.value);
      if (box.checked) chosen.get(box.value).box = box;
    }
  };
  const choose = (box) => {
    if (box.checked) {
      const { name, may, until, has } = box.dataset, person = { name, may: may.split(" "), until, has, box };
      chosen.set(box.value, person);
      if (chosen.size === 1) fill(person);
    } else chosen.delete(box.value);
    show();
  };
  people.addEventListener("change", (event) => choose(event.target));

  // On small screens a button leads from the list to the form, unless that is already visible.
  new IntersectionObserver(([entry]) => { inView = entry.isIntersecting; jump.hidden = !chosen.size || inView; }).observe(access);

  let request, wait;
  const refresh = async () => {
    request?.abort();
    request = new AbortController();
    const url = `${filter.getAttribute("action")}?${new URLSearchParams(new FormData(filter))}`;
    people.setAttribute("aria-busy", "true");
    try {
      const fresh = await load(url, "people", request.signal);
      if (!fresh) return location.reload(); // signed out
      people.innerHTML = fresh.innerHTML;
      mark();
      show();
      people.removeAttribute("aria-busy");
    } catch (error) {
      if (error.name === "AbortError") return;
      people.removeAttribute("aria-busy");
      people.textContent = "The list could not be loaded. Wait a moment, then try again.";
    }
  };
  filter.addEventListener("input", (event) => {
    clearTimeout(wait);
    wait = setTimeout(refresh, event.target.type === "search" ? 350 : 0);
  });
  filter.addEventListener("submit", (event) => { event.preventDefault(); clearTimeout(wait); refresh(); });
  filter.querySelector("button").hidden = true;

  for (const box of boxes()) if (box.checked) choose(box); // kept by the browser after going back
  show();
}
