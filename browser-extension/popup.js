document.addEventListener("DOMContentLoaded", async () => {
  const preview = document.getElementById("url-preview");
  const btn = document.getElementById("send-btn");
  const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
  const currentUrl = (tab && tab.url) || "";
  preview.textContent = currentUrl || "No active HTTP(S) URL";

  btn.addEventListener("click", () => {
    if (!/^https?:\/\//i.test(currentUrl)) {
      preview.textContent = "Open an http:// or https:// page first.";
      return;
    }
    const proto = "silksave://download?url=" + encodeURIComponent(currentUrl);
    chrome.tabs.update(tab.id, { url: proto });
    window.close();
  });
});
