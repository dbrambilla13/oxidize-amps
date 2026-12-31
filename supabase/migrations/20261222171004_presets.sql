-- One row per preset. `id` is the preset's own and stays with it when it changes slot.
create table public.presets (
  user_id uuid not null default auth.uid() references auth.users (id) on delete cascade,
  id uuid not null,
  bank smallint not null check (bank between 0 and 7),
  slot smallint not null check (slot between 0 and 7),
  content jsonb not null check (pg_column_size(content) < 262144),
  deleted boolean not null default false,
  rev integer not null default 1,
  updated_at timestamptz not null default now(),
  primary key (user_id, id)
);

-- What each save replaced, for 30 days.
create table public.preset_versions (
  user_id uuid not null,
  id uuid not null,
  rev integer not null,
  bank smallint not null,
  slot smallint not null,
  content jsonb not null,
  deleted boolean not null,
  updated_at timestamptz not null,
  primary key (user_id, id, rev),
  foreign key (user_id, id) references public.presets (user_id, id) on delete cascade
);

create schema private;
revoke all on schema private from public;

-- A save says which revision it started from by sending the next one; the client filters on the
-- old one, so a save from a stale copy changes no row.
create function private.preset_saved() returns trigger
language plpgsql security definer set search_path = '' as $$
begin
  if tg_op = 'INSERT' then
    new.rev := 1;
  else
    if new.rev <> old.rev + 1 then
      raise exception 'stale revision' using errcode = '40001';
    end if;
    insert into public.preset_versions (user_id, id, rev, bank, slot, content, deleted, updated_at)
    values (old.user_id, old.id, old.rev, old.bank, old.slot, old.content, old.deleted, old.updated_at);
    delete from public.preset_versions
    where user_id = old.user_id and updated_at < now() - interval '30 days' and rev < old.rev;
  end if;
  new.updated_at := now();
  return new;
end $$;
revoke all on function private.preset_saved() from public;

create trigger preset_saved before insert or update on public.presets
for each row execute function private.preset_saved();

alter table public.presets enable row level security;
alter table public.preset_versions enable row level security;

-- Only accounts made with Google: while the Google app is in testing, only its test users.
create policy "own presets: read" on public.presets for select to authenticated
using ((select auth.uid()) = user_id);
create policy "own presets: add" on public.presets for insert to authenticated
with check ((select auth.uid()) = user_id
  and (select auth.jwt() -> 'app_metadata' ->> 'provider') = 'google');
create policy "own presets: change" on public.presets for update to authenticated
using ((select auth.uid()) = user_id)
with check ((select auth.uid()) = user_id
  and (select auth.jwt() -> 'app_metadata' ->> 'provider') = 'google');
create policy "own versions: read" on public.preset_versions for select to authenticated
using ((select auth.uid()) = user_id);

revoke all on public.presets, public.preset_versions from anon, authenticated;
grant select on public.presets, public.preset_versions to authenticated;
grant insert (id, bank, slot, content, deleted) on public.presets to authenticated;
grant update (bank, slot, content, deleted, rev) on public.presets to authenticated;
