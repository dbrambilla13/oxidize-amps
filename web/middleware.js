// Vercel runs this before it serves the app itself: only a signed-in player who may play gets it.
export const config = { matcher: "/amp_bg.wasm" };

const SUPABASE = "https://oajeaqrvkdglyzklcvhc.supabase.co";
const KEY = "sb_publishable_HxuEYsZseYBZpQ9kHKNegg_rhTYRXcp";

const refuse = (status) => new Response(null, { status, headers: { "Cache-Control": "no-store" } });

export default async function middleware(request) {
  const token = /(?:^|; )token=([\w.-]+)/.exec(request.headers.get("cookie") ?? "")?.[1];
  if (!token) return refuse(401);
  const answer = await fetch(`${SUPABASE}/auth/v1/user`, {
    headers: { apikey: KEY, Authorization: `Bearer ${token}` },
  });
  if (!answer.ok) return refuse(401);
  // The ids of the accounts that may play, separated by spaces; "*" lets every account in.
  const players = (process.env.PLAYERS ?? "").split(" ");
  const { id } = await answer.json();
  if (!players.includes("*") && !players.includes(id)) return refuse(403);
  // Nothing returned: Vercel goes on and serves the file.
}
