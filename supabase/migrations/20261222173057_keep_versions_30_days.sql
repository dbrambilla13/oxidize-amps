-- The 30 days count from when a version was replaced, not from when it was saved: an old preset's
-- last version was dropped at the player's next save.
alter table public.preset_versions add column replaced_at timestamptz not null default now();

create or replace function private.preset_saved() returns trigger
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
    where user_id = old.user_id and replaced_at < now() - interval '30 days';
  end if;
  new.updated_at := now();
  return new;
end $$;
