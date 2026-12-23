-- SC2.24: indexes OpenEMR's database.sql does not have, for lookups this
-- server makes on tables that grow without end (audit A-14). Written by hand.
CREATE INDEX "form_care_plan__id" ON "form_care_plan" ("id");
CREATE INDEX "form_care_plan__pid_encounter" ON "form_care_plan" ("pid", "encounter");
CREATE INDEX "log_comment_encrypt__log_id" ON "log_comment_encrypt" ("log_id");
CREATE INDEX "api_log__log_id" ON "api_log" ("log_id");
CREATE INDEX "log__date" ON "log" ("date");
