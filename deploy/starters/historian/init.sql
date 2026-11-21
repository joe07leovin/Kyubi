-- Historian for {{ site }}: one table per machine kind, history kept {{ num retention_days }} days.
-- Rendered by `kyubi deploy plan`; run once by the database on first start.
CREATE EXTENSION IF NOT EXISTS timescaledb;
{{#each machine_kinds as mk}}
-- Machine kind {{ id mk.name }}.
CREATE TABLE IF NOT EXISTS "{{ id mk.name }}" (
    time    timestamptz      NOT NULL,
    machine text             NOT NULL,
    measure text             NOT NULL{{#if mk.measures}}
        CHECK (measure IN ({{#each mk.measures as m}}'{{ id m }}'{{#if m_more}}, {{/if}}{{/each}})){{/if}},
    value   double precision,
    quality text
);
SELECT create_hypertable('"{{ id mk.name }}"', 'time', if_not_exists => TRUE);
CREATE INDEX IF NOT EXISTS "{{ id mk.name }}_machine" ON "{{ id mk.name }}" (machine, measure, time DESC);
SELECT add_retention_policy('"{{ id mk.name }}"', INTERVAL '{{ num retention_days }} days', if_not_exists => TRUE);
{{/each}}
