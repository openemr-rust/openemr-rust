-- SC2.23: a collation comparing text as OpenEMR's MySQL default
-- (utf8mb4_general_ci) mostly does, ignoring case and accents, for the
-- searches and orderings that depend on it (audit W-04). ICU strength 1
-- ("primary"), nondeterministic, so equality and LIKE use it too.
CREATE COLLATION IF NOT EXISTS openemr_ci (provider = icu, locale = 'und-u-ks-level1', deterministic = false);
