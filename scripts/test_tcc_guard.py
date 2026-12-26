import contextlib
import io
import json
import sqlite3
import subprocess
import tempfile
import unittest
from contextlib import closing
from pathlib import Path
from unittest import mock

import tcc_guard as guard
from post_merge_mac import GUARD_SKIPPED, GUARD_SOURCES

PREFIX = "/Users/person/Library/Caches/soyeht-e2e/0123456789abcdef/bin/"


def log_line(process, message):
    return json.dumps({"processID": process, "eventMessage": message})


class TccGuardTests(unittest.TestCase):
    def test_a_skipped_check_is_said_in_one_line_that_the_mac_only_run_finds(self):
        failed = subprocess.CompletedProcess([], 1, "", "log: cannot open\n  the store\n")
        with tempfile.TemporaryDirectory() as directory, contextlib.redirect_stdout(io.StringIO()) as output, \
                mock.patch.object(guard, "current_records", side_effect=sqlite3.OperationalError("un\nable")), \
                mock.patch.object(guard.subprocess, "run", return_value=failed):
            guard.snapshot(Path(directory) / "state.json")
            self.assertEqual(guard.check(Path(directory) / "state.json"), 0)
        self.assertEqual({line[1] for line in GUARD_SKIPPED.finditer(output.getvalue())}, GUARD_SOURCES)

    def test_reads_only_path_records_under_the_prefix(self):
        with tempfile.TemporaryDirectory() as directory:
            database = Path(directory) / "TCC.db"
            with closing(sqlite3.connect(database)) as connection:
                connection.execute(
                    "create table access (service text, client text, client_type integer,"
                    " last_modified integer)")
                connection.executemany("insert into access values (?, ?, ?, ?)", [
                    ("kTCCServiceSystemPolicyAppBundles", PREFIX + "soyeht-ptyd", 1, 10),
                    ("kTCCServiceAppleEvents", "/private/tmp/other/soyeht-ptyd", 1, 11),
                    ("kTCCServiceAppleEvents", PREFIX + "bundle.id", 0, 12),
                ])
                connection.commit()
            records = guard.read_records(database, PREFIX)
        self.assertEqual(records, {f"kTCCServiceSystemPolicyAppBundles\t{PREFIX}soyeht-ptyd": 10})

    def test_reports_added_and_modified_records_only(self):
        before = {"a": 1, "b": 2}
        after = {"a": 1, "b": 3, "c": 4}
        self.assertEqual(guard.changed_records(before, after), ["b", "c"])
        self.assertEqual(guard.changed_records(after, after), [])

    def test_joins_request_service_and_subject_for_the_prefix(self):
        lines = [
            log_line(640, "AUTHREQ_CTX: msgID=414.1, function=TCCAccessRequest,"
                          " service=kTCCServiceSystemPolicyAppBundles, preflight=yes"),
            log_line(640, f"AUTHREQ_SUBJECT: msgID=414.1, subject={PREFIX}soyeht-ptyd,"),
            # The developer-tool preflight at every exec is ignored.
            log_line(421, f"AUTHREQ_SUBJECT: msgID=414.2, subject={PREFIX}soyeht-ptyd,"),
            log_line(421, "AUTHREQ_CTX: msgID=414.2, function=TCCAccessRequest,"
                          " service=kTCCServiceDeveloperTool, preflight=yes"),
            log_line(640, "AUTHREQ_CTX: msgID=414.3, service=kTCCServiceAppleEvents,"),
            log_line(640, "AUTHREQ_SUBJECT: msgID=414.3, subject=/Applications/Other.app,"),
            "not json",
        ]
        self.assertEqual(guard.requests_in_log(lines, PREFIX),
                         [f"kTCCServiceSystemPolicyAppBundles for {PREFIX}soyeht-ptyd"])

    def test_names_the_accessing_executable_of_a_request_charged_to_terminal(self):
        # A program started from Terminal is charged to Terminal: only the attribution names it.
        terminal = "/System/Applications/Utilities/Terminal.app/Contents/MacOS/Terminal"
        lines = [
            log_line(640, "AUTHREQ_CTX: msgID=414.5, function=TCCAccessRequest,"
                          " service=kTCCServiceSystemPolicyAppData, preflight=no"),
            log_line(640, f"AUTHREQ_SUBJECT: msgID=414.5, subject={terminal},"),
            log_line(640, "AUTHREQ_ATTRIBUTION: msgID=414.5, attribution={accessing={TCCDProcess:"
                          f" identifier=soyeht-engine, pid=912, auid=501, euid=501,"
                          f" binary_path={PREFIX}soyeht-engine}}, requesting={{TCCDProcess:"
                          f" identifier=com.apple.Terminal, pid=640, auid=501, euid=501,"
                          f" binary_path={terminal}}}, }},"),
        ]
        self.assertEqual(guard.requests_in_log(lines, PREFIX),
                         [f"kTCCServiceSystemPolicyAppData for {PREFIX}soyeht-engine"])

    def test_an_attribution_of_another_program_is_not_a_request_of_ours(self):
        lines = [
            log_line(89, "AUTHREQ_CTX: msgID=86.1, function=TCCAccessRequest,"
                         " service=kTCCServiceListenEvent, preflight=yes"),
            log_line(89, "AUTHREQ_ATTRIBUTION: msgID=86.1, attribution={accessing={TCCDProcess:"
                         " identifier=com.apple.powerd, pid=54, auid=0, euid=0,"
                         " binary_path=/System/Library/CoreServices/powerd.bundle/powerd},"
                         " requesting={TCCDProcess: identifier=com.apple.WindowServer, pid=86,"
                         " auid=88, euid=88, binary_path=/System/Library/PrivateFrameworks/"
                         "SkyLight.framework/Versions/A/Resources/WindowServer}, },"),
        ]
        self.assertEqual(guard.requests_in_log(lines, PREFIX), [])

    def test_an_unreadable_database_skips_the_record_check(self):
        with tempfile.TemporaryDirectory() as directory:
            missing = Path(directory) / "missing.db"
            with self.assertRaises(sqlite3.Error):
                guard.read_records(missing, PREFIX)


if __name__ == "__main__":
    unittest.main()
