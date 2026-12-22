// The home page's only script: copies the address.
for (const button of document.querySelectorAll("[data-copy]")) {
  if (!navigator.clipboard) break;
  button.hidden = false;
  button.addEventListener("click", async () => {
    const status = document.getElementById("copied");
    try {
      await navigator.clipboard.writeText(button.dataset.copy);
    } catch {
      // Not allowed in this browser: select the address instead.
      getSelection().selectAllChildren(button.previousElementSibling);
      status.textContent = "Your browser blocked copying. The address is selected, so you can copy it yourself.";
      return;
    }
    button.textContent = "Copied";
    status.textContent = "The address is copied.";
    setTimeout(() => { button.textContent = "Copy address"; status.textContent = ""; }, 2500);
  });
}
