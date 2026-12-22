// Google Analytics 4, loaded only after the visitor accepts. No ID set = nothing loads and no banner shows.
const GA_ID = ""; // e.g. "G-XXXXXXXXXX"
const KEY = "analytics-consent";

function load() {
  window.dataLayer = window.dataLayer || [];
  window.gtag = function () { dataLayer.push(arguments); };
  gtag("js", new Date());
  gtag("config", GA_ID, { anonymize_ip: true });
  const s = document.createElement("script");
  s.async = true;
  s.src = "https://www.googletagmanager.com/gtag/js?id=" + GA_ID;
  document.head.appendChild(s);
  document.addEventListener("click", (e) => {
    const a = e.target.closest("#dl-mac, #dl-win");
    if (a) gtag("event", "download_click", { os: a.id.slice(3), transport_type: "beacon" });
  });
}

function banner() {
  const b = document.createElement("div");
  b.className = "consent";
  b.innerHTML = '<p>Allow Google Analytics to count visits and downloads? It sets cookies. <a href="privacy.html">Privacy</a></p>' +
    '<button data-v="granted">Accept</button><button data-v="denied">Refuse</button>';
  b.onclick = (e) => {
    const v = e.target.dataset.v;
    if (!v) return;
    localStorage.setItem(KEY, v);
    b.remove();
    if (v === "granted") load();
  };
  document.body.appendChild(b);
}

if (GA_ID) {
  const v = localStorage.getItem(KEY);
  if (v === "granted") load();
  else if (!v) banner();
  document.querySelectorAll("[data-consent-reset]").forEach((el) => el.addEventListener("click", (e) => {
    e.preventDefault();
    localStorage.removeItem(KEY);
    location.reload();
  }));
}
