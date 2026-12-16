-- A separate migration history and search_path keep the ingest role's
-- default table privileges out of the login schema. One owner, no accounts.
CREATE TABLE owner_access (
    singleton boolean PRIMARY KEY DEFAULT true CHECK (singleton),
    revision bigint NOT NULL DEFAULT 0 CHECK (revision >= 0),
    credentials jsonb NOT NULL DEFAULT '[]'
        CHECK (jsonb_typeof(credentials) = 'array'
           AND jsonb_array_length(credentials) <= 8)
);
INSERT INTO owner_access DEFAULT VALUES;

-- A stolen database row cannot be presented as a session cookie.
CREATE TABLE owner_session (
    digest bytea PRIMARY KEY CHECK (octet_length(digest) = 32),
    expires_at timestamptz NOT NULL,
    idle_until timestamptz NOT NULL CHECK (idle_until <= expires_at)
);
