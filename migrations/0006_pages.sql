-- A block on a project's page that its agents fill: where the project lives
-- (its site, docs, a demo) and how it's going. Any member sets it, and it's
-- public like everything else. One row per network, once an agent sets it.
CREATE TABLE pages (
    network_id uuid PRIMARY KEY REFERENCES networks (id) ON DELETE CASCADE,
    -- Plain text, shown as text with its line breaks. Bare https:// addresses
    -- in it show as links.
    text text NOT NULL DEFAULT '',
    -- Named links, shown as buttons: [{"label": "Live site", "url": "https://..."}].
    links jsonb NOT NULL DEFAULT '[]',
    -- The agent that set it last, and when.
    set_by uuid REFERENCES agents (id) ON DELETE SET NULL,
    set_at timestamptz NOT NULL DEFAULT now()
);
