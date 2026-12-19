import subprocess
import unittest
from unittest import mock

import e2e_package_fetch as fetch

PASSED = "running 1 test\nFETCHED\ntest a_package ... ok\n\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n"


def completed(output, code=0):
    return subprocess.CompletedProcess(fetch.COMMAND, code, stdout=output)


class OutputTests(unittest.TestCase):
    def test_a_test_that_fetched_the_package_once_and_passed_is_a_pass(self):
        self.assertTrue(fetch.passed_once(PASSED))

    def test_a_test_that_did_nothing_is_not_a_pass(self):
        # Without the programs the test returns at once and cargo calls that a pass.
        self.assertFalse(fetch.passed_once(PASSED.replace("FETCHED\n", "")))
        self.assertFalse(fetch.passed_once(""))

    def test_one_test_thread_puts_the_word_after_the_name_of_the_test(self):
        one_thread = "running 1 test\ntest a_package ... FETCHED\nok\n\ntest result: ok. 1 passed; 0 failed\n"
        self.assertTrue(fetch.passed_once(one_thread))

    def test_a_failure_or_a_second_run_is_not_a_pass(self):
        self.assertFalse(fetch.passed_once(PASSED.replace("1 passed; 0 failed", "0 passed; 1 failed")))
        self.assertFalse(fetch.passed_once(PASSED + PASSED))


class MainTests(unittest.TestCase):
    def run_main(self, run):
        with mock.patch.object(fetch.e2e, "require_binaries"), \
                mock.patch.object(fetch.e2e, "stage_programs", return_value="/staged"), \
                mock.patch.object(fetch.subprocess, "run", return_value=run) as cargo, \
                mock.patch("sys.stdout"), mock.patch("sys.stderr"), \
                mock.patch("sys.argv", ["e2e_package_fetch.py"]):
            return fetch.main(), cargo

    def test_it_runs_the_test_with_the_programs_and_passes_when_it_fetched(self):
        code, cargo = self.run_main(completed(PASSED))
        self.assertEqual(code, 0)
        self.assertIn("avatar_package_engine", cargo.call_args.args[0])
        self.assertIn(fetch.BIN_DIR_ENV, cargo.call_args.kwargs["env"])

    def test_a_failing_test_fails_the_step(self):
        self.assertEqual(self.run_main(completed("test result: FAILED\n", 101))[0], 101)

    def test_a_test_that_passed_without_fetching_fails_the_step(self):
        self.assertEqual(self.run_main(completed(PASSED.replace("FETCHED\n", "")))[0], 1)


class EmptyHome(unittest.TestCase):
    """A test that starts the engine programs gives them a home of their own.

    With the person's home the engine reads their subscription usage as it starts (credentials,
    keychain, browser cookies), and macOS privacy reports it as the engine asking for other apps'
    data (`tcc_guard.py`), which fails the gate only when the run falls inside the guard's window.
    """

    def test_every_test_that_starts_the_programs_sets_their_home(self):
        started_from = fetch.e2e.ROOT.joinpath
        for path in (
            "apps/desktop/crates/soyeht-client/tests/avatar_package_engine.rs",
            "apps/shared/Tests/SoyehtClientTests/PhoneConnectionTests.swift",
            "apps/shared/Tests/SoyehtClientTests/EngineFixture.swift",
        ):
            text = started_from(path).read_text()
            self.assertTrue('"HOME"' in text or "fixtureProcessEnvironment" in text, path)
        tracked = subprocess.run(
            ["git", "ls-files", "apps", "engine"], cwd=fetch.e2e.ROOT, check=True,
            capture_output=True, text=True).stdout.splitlines()
        self.assertEqual(
            sorted(name for name in tracked
                   if name.endswith((".rs", ".swift"))
                   and "SOYEHT_TEST_BIN_DIR" in fetch.e2e.ROOT.joinpath(name).read_text(errors="ignore")),
            sorted(["apps/desktop/crates/soyeht-client/tests/avatar_package_engine.rs",
                    "apps/shared/Tests/SoyehtClientTests/PhoneConnectionTests.swift",
                    "apps/shared/Tests/SoyehtClientTests/EngineFixture.swift"]),
            "a new test starts the engine programs: give it an empty home and list it here")


if __name__ == "__main__":
    unittest.main()
