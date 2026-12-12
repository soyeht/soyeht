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


if __name__ == "__main__":
    unittest.main()
