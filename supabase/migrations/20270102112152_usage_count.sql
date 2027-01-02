-- The anonymous usage count (docs/DESIGN.md, "Usage count"): one row per computer and hour of use.
-- No identifier and no address: only the hour, and the days since that computer's last row.
create table public.usage_hours (
  hour timestamptz not null default date_trunc('hour', now()),
  gap_days int check (gap_days between 0 and 36500) -- null the first time
);
create index usage_hours_hour on public.usage_hours (hour);

-- No policies: nobody reads or writes it through the API, except by the function below.
alter table public.usage_hours enable row level security;
revoke all on public.usage_hours from public, anon, authenticated;

create function public.count_usage(gap_days int) returns void
language plpgsql security definer set search_path = '' as $$
begin
  -- Anyone can call this: a flood must not fill the database.
  if (select count(*) from public.usage_hours u where u.hour = date_trunc('hour', now())) >= 5000 then
    raise exception 'Too many requests this hour';
  end if;
  insert into public.usage_hours (gap_days) values (count_usage.gap_days);
end $$;
revoke all on function public.count_usage(int) from public, authenticated;
grant execute on function public.count_usage(int) to anon;
