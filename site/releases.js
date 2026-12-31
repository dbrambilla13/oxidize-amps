// Shared by the home and the releases page: how a GitHub release is shown.
const REPO = "dbrambilla13/oxidize-amps";

function releaseDate(rel) {
  return new Date(rel.published_at).toLocaleDateString("en-GB", { day: "numeric", month: "long", year: "numeric" });
}

function releaseNotes(rel) {
  return markdown(english((rel.body || "").replace(/\r/g, "")));
}

// Releases up to 0.3.0-beta.4 hold "### English" and "### Italiano" sections: keep the English.
function english(md) {
  const m = md.match(/^###\s+English\s*$([\s\S]*?)(?=^###\s+Italiano\s*$|(?![\s\S]))/im);
  return m ? m[1] : md;
}

// Enough Markdown for release notes: paragraphs, "- " lists (with indented continuation
// lines), **bold** and `code`.
function markdown(md) {
  const inline = (s) => escapeHtml(s)
    .replace(/\*\*(.+?)\*\*/g, "<b>$1</b>")
    .replace(/`([^`]+)`/g, "<code>$1</code>");
  const blocks = []; // {type: "p" | "li", text}
  for (const raw of md.split("\n")) {
    const line = raw.trimEnd();
    const last = blocks[blocks.length - 1];
    const item = line.match(/^\s*[-*]\s+(.*)$/);
    if (item) blocks.push({ type: "li", text: item[1] });
    else if (line.trim() === "") blocks.push({ type: "gap" });
    else if (last && last.type !== "gap") last.text += " " + line.trim();
    else blocks.push({ type: "p", text: line.trim() });
  }
  let html = "", list = false;
  for (const b of blocks) {
    if (b.type === "li" && !list) { html += "<ul>"; list = true; }
    if (b.type !== "li" && list) { html += "</ul>"; list = false; }
    if (b.type === "li") html += `<li>${inline(b.text)}</li>`;
    if (b.type === "p") html += `<p>${inline(b.text)}</p>`;
  }
  if (list) html += "</ul>";
  return html;
}

function escapeHtml(s) {
  return String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
}
