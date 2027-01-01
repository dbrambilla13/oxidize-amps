// Sign in with Google through the preset sync's Supabase project (OAuth with PKCE).
const SUPABASE = "https://oajeaqrvkdglyzklcvhc.supabase.co";
// Public by design, as in the app: what it may reach is decided by the server.
const KEY = "sb_publishable_HxuEYsZseYBZpQ9kHKNegg_rhTYRXcp";
const SESSION = "session";
const VERIFIER = "verifier";

const base64url = (bytes) =>
  btoa(String.fromCharCode(...bytes))
    .replaceAll("+", "-")
    .replaceAll("/", "_")
    .replaceAll("=", "");

export async function signIn() {
  const verifier = base64url(crypto.getRandomValues(new Uint8Array(32)));
  localStorage.setItem(VERIFIER, verifier);
  const hash = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(verifier));
  const query = new URLSearchParams({
    provider: "google",
    redirect_to: `${location.origin}/`,
    code_challenge: base64url(new Uint8Array(hash)),
    code_challenge_method: "s256",
  });
  location.assign(`${SUPABASE}/auth/v1/authorize?${query}`);
}

async function token(grant, body) {
  const answer = await fetch(`${SUPABASE}/auth/v1/token?grant_type=${grant}`, {
    method: "POST",
    headers: { apikey: KEY, "Content-Type": "application/json" },
    body: JSON.stringify(body),
  });
  if (!answer.ok) throw new Error(`The sign-in did not work (${answer.status}): try again.`);
  const session = await answer.json();
  const { refresh_token, expires_at } = session;
  localStorage.setItem(SESSION, JSON.stringify({ refresh_token, expires_at }));
  // middleware.js asks for it before it serves the app.
  document.cookie = `token=${session.access_token}; Path=/; Secure; SameSite=Lax; Max-Age=${session.expires_in}`;
}

/// Whether the player is signed in, coming back from Google included.
export async function signedIn() {
  const query = new URLSearchParams(location.search);
  if (query.has("code") || query.has("error")) history.replaceState(null, "", "/");
  if (query.has("error")) throw new Error(query.get("error_description") ?? query.get("error"));
  const verifier = localStorage.getItem(VERIFIER);
  if (query.has("code") && verifier) {
    localStorage.removeItem(VERIFIER);
    await token("pkce", { auth_code: query.get("code"), code_verifier: verifier });
    return true;
  }
  const session = JSON.parse(localStorage.getItem(SESSION) ?? "null");
  if (!session) return false;
  if (session.expires_at - 60 > Date.now() / 1000) return true;
  try {
    await token("refresh_token", { refresh_token: session.refresh_token });
    return true;
  } catch {
    signOut();
    return false;
  }
}

export function signOut() {
  localStorage.removeItem(SESSION);
  document.cookie = "token=; Path=/; Secure; SameSite=Lax; Max-Age=0";
}
