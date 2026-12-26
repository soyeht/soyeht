-- The size of a version sits after its text in the row, so reading it walks through the whole
-- text. With the size in the index, the clean-up of the history at each save and a page of the
-- history read no text.
DROP INDEX editor_file_history;
CREATE INDEX editor_file_history ON editor_file_versions(file_id, ordinal DESC, byte_count);

PRAGMA user_version = 44;
