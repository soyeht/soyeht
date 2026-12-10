-- The build of an avatar's package (ADR 0166 slice 9b, contract 19 section 7): its state, why the
-- last build failed, and the hash and the file list of the package that is ready. `build_state` is
-- text the engine does not constrain, as `kind` is. A build that was running when the engine
-- stopped is failed with the kind `interrupted` when the engine starts again, so a state of
-- `building` is only ever a build that is running. The columns are added by the migration code,
-- which checks that the table does not have them already (a database whose version was set back
-- runs the migration again).
PRAGMA user_version = 40;
