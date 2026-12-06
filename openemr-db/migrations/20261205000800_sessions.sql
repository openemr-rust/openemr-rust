-- Not from database.sql: the session table of axa-web-session 0.3
-- (axum_session_sqlx 0.13), as postgres_table_sql("sessions") gives it, made
-- here so the service never creates tables at run time (AC4.42).
CREATE TABLE IF NOT EXISTS sessions (
    "id" VARCHAR(128) NOT NULL PRIMARY KEY,
    "expires" BIGINT NULL,
    "session" TEXT NOT NULL
);
