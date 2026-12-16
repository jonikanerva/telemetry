-- Run after the isolated auth migrations, as their owner. The role and
-- schema parameters let the database tests run in independent namespaces.
-- The optional password reaches the script as a transaction-local bind.
DO $auth$
DECLARE
    login_role text := coalesce(nullif(current_setting('telemetry.auth_role', true), ''), 'telemetry_auth');
    ns text := current_schema();
    new_password text := nullif(current_setting('telemetry.auth_password', true), '');
BEGIN
    PERFORM pg_advisory_xact_lock(hashtext('telemetry.roles'));
    IF ns IS DISTINCT FROM login_role OR ns !~ '^[a-z_][a-z0-9_]{0,62}$'
       OR NOT EXISTS (SELECT FROM pg_namespace WHERE nspname = ns AND nspowner = current_user::regrole)
    THEN
        RAISE EXCEPTION 'expected the private authentication schema';
    END IF;
    IF NOT EXISTS (SELECT FROM pg_roles WHERE rolname = login_role) THEN
        EXECUTE format('CREATE ROLE %I NOLOGIN', login_role);
    END IF;
    IF EXISTS (SELECT FROM pg_roles WHERE rolname = login_role AND
               (rolsuper OR rolcreaterole OR rolcreatedb OR rolreplication OR rolbypassrls))
       OR EXISTS (SELECT FROM pg_auth_members WHERE member = login_role::regrole)
    THEN
        RAISE EXCEPTION 'expected an unprivileged authentication role';
    END IF;

    EXECUTE format('ALTER ROLE %I CONNECTION LIMIT 3', login_role);
    EXECUTE format('ALTER ROLE %I SET search_path = %I', login_role, ns);
    EXECUTE format('ALTER ROLE %I SET statement_timeout = %L', login_role, '10s');
    EXECUTE format('ALTER ROLE %I SET idle_in_transaction_session_timeout = %L', login_role, '15s');
    EXECUTE format('REVOKE ALL ON SCHEMA %I FROM PUBLIC, %I', ns, login_role);
    EXECUTE format('REVOKE ALL ON ALL TABLES IN SCHEMA %I FROM PUBLIC, %I', ns, login_role);
    EXECUTE format('GRANT CONNECT ON DATABASE %I TO %I', current_database(), login_role);
    EXECUTE format('GRANT USAGE ON SCHEMA %I TO %I', ns, login_role);
    EXECUTE format('GRANT SELECT, UPDATE (credentials, revision) ON %I.owner_access TO %I', ns, login_role);
    EXECUTE format('GRANT SELECT, INSERT, UPDATE (idle_until), DELETE ON %I.owner_session TO %I', ns, login_role);
    IF new_password IS NOT NULL THEN
        IF new_password !~ '^[a-zA-Z0-9]{32,128}$' THEN
            RAISE EXCEPTION 'invalid authentication role password';
        END IF;
        EXECUTE format('ALTER ROLE %I LOGIN PASSWORD %L', login_role, new_password);
    END IF;
END
$auth$;
