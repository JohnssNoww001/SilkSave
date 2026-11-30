function sendToSilkSave(url, tabId) {
  if (!url || !/^https?:\/\//i.test(url)) return;
  const proto = "silksave://download?url=" + encodeURIComponent(url);
  if (tabId) {
    chrome.tabs.update(tabId, { url: proto }).catch(() => {
      chrome.tabs.create({ url: proto });
    });
  } else {
    chrome.tabs.create({ url: proto });
  }
}

chrome.runtime.onInstalled.addListener(() => {
  chrome.contextMenus.create({
    id: "silksave-send-page",
    title: "Download Page with Silk Save",
    contexts: ["page", "video", "audio"]
  });
  chrome.contextMenus.create({
    id: "silksave-send-link",
    title: "Download Link with Silk Save",
    contexts: ["link"]
  });
});

chrome.contextMenus.onClicked.addListener((info, tab) => {
  const target = info.linkUrl || info.srcUrl || info.pageUrl || (tab && tab.url);
  sendToSilkSave(target, tab && tab.id);
});
