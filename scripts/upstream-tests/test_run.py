#!/usr/bin/env python3
"""Unit tests of scripts/upstream-tests (parsing, classification, rerun planning, compare's rerun
line, the repository-cache wrapper, dry runs, the not-applicable list, --test-filter checks). Usage: python3 -B scripts/upstream-tests/test_run.py
[help | unittest arguments]. Writes only under a temporary directory in
~/.cache/blaze/work/upstream-tests-unit (deleted at the end)."""

import contextlib
import importlib.machinery
import importlib.util
import io
import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest

sys.dont_write_bytecode = True
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import ut_common as u  # noqa: E402

WORK = os.path.expanduser("~/.cache/blaze/work/upstream-tests-unit")


def load_tool(name):
    loader = importlib.machinery.SourceFileLoader("ut_" + name.replace("-", "_"),
                                                  os.path.join(HERE, name))
    spec = importlib.util.spec_from_loader(loader.name, loader)
    mod = importlib.util.module_from_spec(spec)
    loader.exec_module(mod)
    return mod


run = load_tool("run")
compare = load_tool("compare")

ESC = "\x1b"


def sh_block(name, ok, body="some output"):
    color = (ESC + "[0;32mPASSED" if ok else ESC + "[0;31mFAILED") + ESC + "[0m"
    return "Fri Nov 27 01:00:00 MST 2026\n** %s %s\n%s\n\n%s: %s\n\n" % (
        name, "*" * 40, body, color, name)


class Tmp(unittest.TestCase):
    # The compare tests use small made-up baselines, without the real NOT_APPLICABLE names;
    # NotApplicableTest sets its own list.
    NA = {}

    def setUp(self):
        os.makedirs(WORK, exist_ok=True)
        self.dir = tempfile.mkdtemp(dir=WORK)
        self.old_na = compare.NOT_APPLICABLE
        compare.NOT_APPLICABLE = self.NA

    def tearDown(self):
        compare.NOT_APPLICABLE = self.old_na
        subprocess.run(["chmod", "-R", "u+w", self.dir], check=False)
        shutil.rmtree(self.dir)

    def write(self, rel, text):
        path = os.path.join(self.dir, rel)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "w") as f:
            f.write(text)
        return path


class ParseLogTest(Tmp):
    def test_shell_lines_need_their_start_line(self):
        log = self.write("t.log", sh_block("test_a", True) + sh_block("test_b", False)
                         + "PASSED: test_c\n")
        got = dict((n, st) for n, st, *_ in run.parse_log(log, {"test_a", "test_b", "test_c"}))
        self.assertEqual(got, {"test_a": "pass", "test_b": "fail"})

    def test_names_outside_the_sources_do_not_count(self):
        log = self.write("t.log", sh_block("test_a", True) + sh_block("test_inner", True))
        got = [n for n, *_ in run.parse_log(log, {"test_a"})]
        self.assertEqual(got, ["test_a"])

    def test_no_allowed_names_means_nothing(self):
        log = self.write("t.log", sh_block("test_a", True))
        self.assertEqual(run.parse_log(log, None), [])
        self.assertEqual(run.parse_log(log, set()), [])

    def test_missing_file_is_none(self):
        self.assertIsNone(run.parse_log(os.path.join(self.dir, "nope"), {"test_a"}))

    def test_fail_wins(self):
        log = self.write("t.log", sh_block("test_a", False) + sh_block("test_a", True))
        self.assertEqual(run.parse_log(log, {"test_a"}), [("test_a", "fail", None, None)])

    def test_nested_start_line_hides_the_outer_result(self):
        # An inner suite's output inside test_a: its start line splits test_a's segment, so
        # neither the inner PASSED nor test_a's own result counts (unmeasured, never a pass).
        body = "** test_b %s\nPASSED: test_b\n" % ("*" * 10)
        log = self.write("t.log", sh_block("test_a", True, body))
        got = dict((n, st) for n, st, *_ in run.parse_log(log, {"test_a", "test_b"}))
        self.assertEqual(got, {})

    # --- the audit's constructed logs (H-2) and more ---------------------------------------

    def test_audit_pass_inside_output_then_real_failed(self):
        body = ESC + "[0;32mPASSED" + ESC + "[0m: test_a\n\nmore output"
        log = self.write("t.log", sh_block("test_a", False, body))
        self.assertEqual(run.parse_log(log, {"test_a"}), [("test_a", "fail", None, None)])

    def test_audit_absltest_ok_then_failed(self):
        log = self.write("t.log", "[ RUN      ] C.testA\n[       OK ] C.testA\n"
                         "[  FAILED  ] C.testA\n")
        self.assertEqual(run.parse_log(log, {"C.testA"}), [("C.testA", "fail", None, None)])

    def test_audit_nested_run_in_dump_is_not_a_function(self):
        dump = ("-- Test log: %s\n** test_b %s\nsome inner output\n\n" % ("-" * 59, "*" * 70)
                + ESC + "[0;32mPASSED" + ESC + "[0m: test_b\n\n" + "-" * 72 + "\n")
        log = self.write("t.log", sh_block("test_a", False, dump))
        got = dict((n, st) for n, st, *_ in run.parse_log(log, {"test_a", "test_b"},
                                                           ["test_a", "test_b"]))
        self.assertEqual(got, {"test_a": "fail"})

    def test_audit_nested_run_outside_dump_never_passes(self):
        body = ("** test_b %s\nsome inner output\n\n" % ("*" * 70) + ESC + "[0;32mPASSED"
                + ESC + "[0m: test_b\n\nouter test_a goes on")
        log = self.write("t.log", sh_block("test_a", False, body))
        got = dict((n, st) for n, st, *_ in run.parse_log(log, {"test_a", "test_b"},
                                                           ["test_a", "test_b"]))
        self.assertEqual(got, {"test_a": "fail"})

    def test_audit_unknown_inner_start_line_keeps_the_failure(self):
        dump = "-- Test log: ---\n** test_inner %s\nx\n%s\n" % ("*" * 40, "-" * 72)
        log = self.write("t.log", sh_block("test_a", False, dump))
        self.assertEqual(run.parse_log(log, {"test_a"}), [("test_a", "fail", None, None)])

    def test_finished_xml_takes_nothing_from_the_log(self):
        xml = self.write("test.xml", '<?xml version="1.0" encoding="UTF-8"?><testsuites tests="1">'
                         '<testsuite name="t" tests="1"><testcase name="test_a" status="run" '
                         'classname=""><error message="x"/></testcase></testsuite></testsuites>')
        log = self.write("test.log", sh_block("test_a", False) + sh_block("test_b", True))
        got = run.shard_results(xml, log, {"test_a", "test_b"}, ["test_a", "test_b"])
        self.assertEqual([(n, st) for n, st, *_ in got], [("test_a", "fail")])

    def test_uncoloured_passed_is_test_output(self):
        log = self.write("t.log", sh_block("test_a", True).replace(
            ESC + "[0;32mPASSED" + ESC + "[0m", "PASSED"))
        self.assertEqual(run.parse_log(log, {"test_a"}), [])

    def test_passed_followed_by_more_output_is_not_a_pass(self):
        # A function killed after printing a framework-looking line: test-setup's timeout line.
        log = self.write("t.log", "** test_a %s\nout\n\n" % ("*" * 70) + ESC + "[0;32mPASSED"
                         + ESC + "[0m: test_a\nhang\n-- Test timed out at 2026-11-27 --\n")
        self.assertEqual(run.parse_log(log, {"test_a"}), [])

    def test_passed_needs_a_blank_line_before(self):
        log = self.write("t.log", "** test_a %s\nout\n" % ("*" * 70) + ESC + "[0;32mPASSED"
                         + ESC + "[0m: test_a\n\n")
        self.assertEqual(run.parse_log(log, {"test_a"}), [])

    def test_summary_line_ends_the_last_segment(self):
        log = self.write("t.log", sh_block("test_a", True) + "** 1 / 1 tests passed. %s\n"
                         "$TEST_TMPDIR defined, some defaults will be overridden\n" % ("*" * 40))
        self.assertEqual(run.parse_log(log, {"test_a"}, ["test_a"]),
                         [("test_a", "pass", None, None)])

    TIMED_OUT = ("Fri Nov 27 01:00:00 UTC 2026\n** test_b %s\nhanging output\n"
                 "-- Test timed out at 2026-11-27 01:15:00 UTC --\n-- Test log: %s\nx\n%s\n"
                 "test_b FAILED: terminated by signal TERM.\n" % ("*" * 70, "-" * 59, "-" * 72))

    def test_terminated_function_is_a_timeout_failure(self):
        # Root's ruling: the function was running when the timeout killed the shard.
        log = self.write("t.log", sh_block("test_a", True) + self.TIMED_OUT)
        order = ["test_a", "test_b", "test_c"]
        got = {n: (st, msg) for n, st, _, msg in run.parse_log(log, set(order), order)}
        self.assertEqual(got, {"test_a": ("pass", None), "test_b": (
            "fail", "timeout: test_b FAILED: terminated by signal TERM.")})
        # test_c, the next function, never started: unmeasured (absent).

    def test_timeout_cause_reaches_the_record(self):
        log = self.write("logs/test.log", sh_block("test_a", True) + self.TIMED_OUT)
        got = run.shard_functions("//p:t", [{"shard": 1, "log": "logs/test.log"}], self.dir,
                                  {"test_a", "test_b", "test_c"})
        self.assertEqual(sorted(got), ["//p:t#test_a", "//p:t#test_b"])
        self.assertEqual((got["//p:t#test_b"]["status"], got["//p:t#test_b"]["cause"],
                          got["//p:t#test_b"]["source"]), ("fail", "timeout", "log"))
        self.assertNotIn("cause", got["//p:t#test_a"])

    def test_terminated_line_inside_a_nested_dump_records_nothing(self):
        # A dump inside test_a holds an inner run's terminated line for test_b; test_b never
        # started in this shard's outer structure.
        dump = ("-- Test log: %s\n** test_b %s\n-- Test timed out --\n"
                "test_b FAILED: terminated by signal TERM.\n%s\n" % ("-" * 59, "*" * 70, "-" * 72))
        log = self.write("t.log", sh_block("test_a", True, dump))
        order = ["test_a", "test_b"]
        got = {n: st for n, st, *_ in run.parse_log(log, set(order), order)}
        self.assertEqual(got, {"test_a": "pass"})

    def test_terminated_line_of_own_function_inside_a_dump_records_nothing(self):
        log = self.write("t.log", "** test_a %s\nout\n-- Test log: %s\n"
                         "test_a FAILED: terminated by signal TERM.\n%s\n" % (
                             "*" * 70, "-" * 59, "-" * 72))
        self.assertEqual(run.parse_log(log, {"test_a"}), [])

    def test_fail_message_without_result_line_is_a_failure(self):
        # fail() ran (dump, then its line), then the shard died before the result line.
        log = self.write("t.log", "** test_a %s\nout\n-- Test log: %s\nx\n%s\n"
                         "test_a FAILED: expected foo.\n" % ("*" * 70, "-" * 59, "-" * 72))
        self.assertEqual(run.parse_log(log, {"test_a"}),
                         [("test_a", "fail", None, "test_a FAILED: expected foo.")])

    def test_fail_message_with_the_framework_passed_line_is_unmeasured(self):
        # Audit H-6: the function printed the line (unittest.bash's ERR-trap line in a
        # tolerated subshell) and the framework then reported PASSED: neither pass nor fail.
        for msg in ("test_a FAILED: terminated because this command returned a non-zero status",
                    "test_a FAILED: bad value."):
            log = self.write("t.log", sh_block("test_a", True, msg))
            self.assertEqual(run.parse_log(log, {"test_a"}), [], msg)

    def test_signal_after_the_passed_line_is_unmeasured(self):
        # Audit H-6: SIGTERM between a function's PASSED line and the next start line.
        log = self.write("t.log", sh_block("test_a", True) +
                         "test_a FAILED: terminated by signal TERM.\n")
        order = ["test_a", "test_b"]
        self.assertEqual(run.parse_log(log, set(order), order), [])

    def test_fail_message_without_passed_line_stays_a_failure(self):
        for msg in ("test_a FAILED: terminated by signal TERM.", "test_a FAILED: bad value."):
            log = self.write("t.log", "** test_a %s\nout\n%s\n" % ("*" * 70, msg))
            self.assertEqual([st for _, st, *_ in run.parse_log(log, {"test_a"})], ["fail"], msg)

    def test_fail_message_in_another_segment_only_vetoes(self):
        log = self.write("t.log", sh_block("test_a", True) + sh_block(
            "test_b", True, "test_a FAILED: something."))
        order = ["test_a", "test_b"]
        got = {n: st for n, st, *_ in run.parse_log(log, set(order), order)}
        self.assertEqual(got, {"test_b": "pass"})

    def test_order_mismatch_passes_nothing_but_keeps_failures(self):
        log = self.write("t.log", sh_block("test_b", True) + sh_block("test_c", False))
        got = dict((n, st) for n, st, *_ in run.parse_log(log, {"test_a", "test_b", "test_c"},
                                                           ["test_a", "test_b", "test_c"]))
        self.assertEqual(got, {"test_c": "fail"})

    def test_failure_of_a_name_of_another_shard_is_ignored(self):
        log = self.write("t.log", sh_block("test_a", True, "out\nFAILED: test_b"))
        got = dict((n, st) for n, st, *_ in run.parse_log(log, {"test_a", "test_b"}, ["test_a"]))
        self.assertEqual(got, {"test_a": "pass"})

    def test_absltest_lines(self):
        log = self.write("t.log", "[ RUN      ] C.testA\n[       OK ] C.testA\n"
                         "[ RUN      ] C.testB\nboom\n[  FAILED  ] C.testB\n"
                         "[       OK ] C.testC\n")
        got = dict((n, st) for n, st, *_ in run.parse_log(log, {"C.testA", "C.testB",
                                                                "C.testC"}))
        self.assertEqual(got, {"C.testA": "pass", "C.testB": "fail"})


GOOD_XML = ('<?xml version="1.0" encoding="UTF-8"?><testsuites><testsuite name="x">'
            '<testcase name="test_a" status="run" time="1.5" classname=""></testcase>'
            '<testcase name="test_b" status="run" time="2" classname="">'
            '<error message="bad"><![CDATA[log]]></error></testcase>'
            '</testsuite></testsuites>')


class ShardResultsTest(Tmp):
    allowed = {"test_a", "test_b", "test_c", "test_d"}

    def test_xml_only(self):
        xml = self.write("test.xml", GOOD_XML)
        log = self.write("test.log", sh_block("test_a", True) + sh_block("test_b", False))
        got = run.shard_results(xml, log, self.allowed)
        self.assertEqual(sorted((n, st, src) for n, st, _, _, src in got),
                         [("test_a", "pass", "xml"), ("test_b", "fail", "xml")])

    def test_xml_wins_over_log(self):
        xml = self.write("test.xml", GOOD_XML)
        log = self.write("test.log", sh_block("test_a", False) + sh_block("test_b", True))
        got = {n: st for n, st, *_ in run.shard_results(xml, log, self.allowed)}
        self.assertEqual(got, {"test_a": "pass", "test_b": "fail"})

    def test_sanitized_xml(self):
        xml = self.write("test.xml", GOOD_XML.replace("bad", "bad " + ESC + "[0m"))
        got = run.shard_results(xml, None, self.allowed)
        self.assertEqual({src for *_, src in got}, {"xml-sanitized"})

    def test_unparsable_xml_falls_back_to_log(self):
        xml = self.write("test.xml", GOOD_XML[:-30])
        log = self.write("test.log", sh_block("test_a", True) + sh_block("test_b", False))
        got = sorted((n, st, src) for n, st, _, _, src in run.shard_results(xml, log,
                                                                              self.allowed))
        self.assertEqual(got, [("test_a", "pass", "log"), ("test_b", "fail", "log")])

    def test_writer_overflow_adds_the_failing_function(self):
        # unittest.bash wrote the empty suite, then the perl writer failed on test_b's report.
        xml = self.write("test.xml", '<?xml version="1.0" encoding="UTF-8"?><testsuites>'
                         '<testsuite></testsuite></testsuites>')
        log = self.write("test.log", sh_block("test_b", False) + "/x/unittest.bash: line 670: "
                         "/usr/bin/perl: Argument list too long\n")
        got = run.shard_results(xml, log, self.allowed)
        self.assertEqual(got, [("test_b", "fail", None, None, "log")])

    def test_bazel_stand_in_xml_is_unfinished(self):
        xml = self.write("test.xml", '<?xml version="1.0" encoding="UTF-8"?><testsuites>'
                         '<testsuite name="pkg/t" tests="1"><testcase name="pkg/t" status="run">'
                         '</testcase></testsuite></testsuites>')
        self.assertEqual(run.parse_xml(xml)[2], True)
        log = self.write("test.log", sh_block("test_a", True))
        got = run.shard_results(xml, log, {"test_a"}, ["test_a"])
        self.assertIn(("test_a", "pass", None, None, "log"), got)

    def test_timeout_keeps_finished_functions(self):
        # Bazel's generated XML for a killed test has one testcase named after the target.
        xml = self.write("test.xml", '<?xml version="1.0" encoding="UTF-8"?><testsuites>'
                         '<testsuite name="pkg/t" tests="1"><testcase name="pkg/t" status="run">'
                         '<error message="timeout"/></testcase></testsuite></testsuites>')
        log = self.write("test.log", sh_block("test_a", True) + "** test_c " + "*" * 10 +
                         "\nhanging\n-- Test timed out at 2026-11-27 --\n")
        shards = [{"shard": 1, "xml": os.path.relpath(xml, self.dir),
                   "log": os.path.relpath(log, self.dir)}]
        got = run.shard_functions("//pkg:t", shards, self.dir, {"test_a", "test_c"})
        self.assertEqual({k: (v["status"], v.get("source")) for k, v in got.items()},
                         {"//pkg:t#test_a": ("pass", "log")})

    def test_log_without_xml(self):
        log = self.write("test.log", sh_block("test_a", True))
        shards = [{"shard": 1, "xml": None, "log": os.path.relpath(log, self.dir)}]
        got = run.shard_functions("//pkg:t", shards, self.dir, self.allowed)
        self.assertEqual(list(got), ["//pkg:t#test_a"])

    def test_fail_in_one_shard_is_not_overwritten(self):
        a = self.write("s1/test.log", sh_block("test_a", False))
        b = self.write("s2/test.log", sh_block("test_a", True))
        shards = [{"shard": 1, "log": os.path.relpath(a, self.dir)},
                  {"shard": 2, "log": os.path.relpath(b, self.dir)}]
        got = run.shard_functions("//pkg:t", shards, self.dir, self.allowed)
        self.assertEqual(got["//pkg:t#test_a"]["status"], "fail")


class BepTest(Tmp):
    def bep(self, events):
        return self.write("bep.json", "\n".join(json.dumps(e) for e in events) + "\n")

    def test_failure_detail_is_build_fail(self):
        label = "//src/test/py/bazel:x_test"
        path = self.bep([
            {"id": {"targetCompleted": {"label": label}},
             "completed": {"failureDetail": {"message": "bash failed: genrule"}}},
            {"id": {"buildFinished": {}}, "finished": {"exitCode": {"name": "BUILD_FAILURE"}},
             "lastMessage": True}])
        targets, complete = run.collect(path, self.dir, [label])
        self.assertTrue(complete)
        self.assertEqual(targets[label]["status"], "build_fail")
        self.assertIn("bash failed", targets[label]["error"])

    def test_success_is_not_build_fail(self):
        label = "//pkg:t"
        path = self.bep([{"id": {"targetCompleted": {"label": label}},
                          "completed": {"success": True}}, {"lastMessage": True}])
        targets, _ = run.collect(path, self.dir, [label])
        self.assertEqual(targets[label]["status"], "not_run")

    def test_compare_counts_build_fail_functions_as_lost(self):
        base = self.write("base.json", json.dumps({"passing": {
            "targets": ["//p:t"], "functions": {"//p:t": ["test_a"]}}}))
        new = self.write("new.json", json.dumps({
            "mode": "suite", "runs": [], "targets": {"//p:t": {"status": "build_fail"}},
            "functions": {}, "results": {"//p:t": "build_fail"}}))
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            compare.main([base, new])
        self.assertIn("functions retained 0  lost 1  absent 0", out.getvalue())
        self.assertIn("targets   retained 0  lost 1  absent 0", out.getvalue())


class UnmeasuredTest(Tmp):
    def setUp(self):
        super().setUp()
        self.fns = ["test_%s" % c for c in "abcdefgh"]
        self.test = {"label": "//p:t", "suite": "shell", "srcs": ["t.sh"]}
        self.old = run.source_functions
        run.source_functions = lambda t: list(reversed(self.fns))

    def tearDown(self):
        run.source_functions = self.old
        super().tearDown()

    def shard(self, k, n, text):
        log = self.write("logs/p/t/shard_%d_of_%d/test.log" % (k, n), text)
        return {"shard": k, "log": os.path.relpath(log, self.dir), "xml": None}

    OVER = "/r/src/test/shell/unittest.bash: line 670: /usr/bin/perl: Argument list too long\n"

    def test_overflow_in_a_shard(self):
        # 3 shards: awk NR % 3 == 1 -> positions 1, 4, 7 -> test_a, test_d, test_g.
        sh = self.shard(2, 3, sh_block("test_a", True) + sh_block("test_d", False) + self.OVER)
        functions = {"//p:t#test_a": {"status": "pass"}, "//p:t#test_d": {"status": "fail"}}
        names, notes = run.unmeasured_functions("//p:t", {"shards": [sh]}, self.test, self.dir,
                                                functions)
        self.assertEqual(names, ["test_g"])
        self.assertIn("1 of 3 functions never ran", notes[0])

    def test_unsharded(self):
        sh = {"shard": 1, "log": os.path.relpath(self.write(
            "logs/p/t/test.log", sh_block("test_a", True) + sh_block("test_b", False) +
            self.OVER), self.dir)}
        functions = {"//p:t#test_a": {}, "//p:t#test_b": {}}
        names, _ = run.unmeasured_functions("//p:t", {"shards": [sh]}, self.test, self.dir,
                                            functions)
        self.assertEqual(names, self.fns[2:])

    def test_no_overflow_no_rerun(self):
        sh = self.shard(1, 3, sh_block("test_c", True))
        self.assertEqual(run.unmeasured_functions("//p:t", {"shards": [sh]}, self.test,
                                                  self.dir, {}), ([], []))

    def test_order_mismatch_is_skipped(self):
        sh = self.shard(2, 3, sh_block("test_b", True) + self.OVER)
        names, notes = run.unmeasured_functions("//p:t", {"shards": [sh]}, self.test, self.dir,
                                                {})
        self.assertEqual(names, [])
        self.assertIn("skipped", notes[0])

    def test_per_function_records_are_ignored(self):
        self.assertEqual(run.unmeasured_functions("//p:t", {"invocations": []}, self.test,
                                                  self.dir, {}), ([], []))


class CompareRerunTest(Tmp):
    def test_rerun_line_is_separate(self):
        base = self.write("base.json", json.dumps({"passing": {
            "targets": [], "functions": {"//p:t": ["test_a", "test_b", "test_c"]}}}))
        new = self.write("new.json", json.dumps({
            "mode": "suite", "runs": [], "targets": {"//p:t": {"status": "fail"}},
            "functions": {"//p:t#test_a": {"status": "pass"}},
            "results": {"//p:t": "fail", "//p:t#test_a": "pass"},
            "rerun": {"runs": [{"stamp": "S1"}], "targets": {},
                      "functions": {"//p:t#test_b": {"status": "pass"}}}}))
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            compare.main([base, new])
        text = out.getvalue()
        self.assertIn("functions retained 1  lost 0  absent 2", text)
        self.assertIn("1 of the 1 absent functions that were rerun pass (1 absent not rerun", text)
        self.assertIn("RERUN  //p:t#test_b -> pass", text)

    def test_no_rerun_no_line(self):
        base = self.write("base.json", json.dumps({"passing": {"targets": [], "functions": {}}}))
        new = self.write("new.json", json.dumps({"mode": "suite", "runs": [], "targets": {},
                                                 "functions": {}, "results": {}}))
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            compare.main([base, new])
        self.assertNotIn("rerun", out.getvalue())


class RerunFunctionsTest(Tmp):
    def test_only_planned_names_are_kept(self):
        xml = self.write("logs/p/t/rerun-S/fn-test_g/test.xml", GOOD_XML.replace(
            "test_a", "test_g"))
        rec = {"srcs": [], "invocations": [{
            "function": "test_g", "filter": "test_g", "run": "S", "k": 0, "status": "pass",
            "shards": [{"shard": 1, "xml": os.path.relpath(xml, self.dir), "log": None}]}]}
        rerun = {"targets": {"//p:t": rec}, "functions": {"//q:u#test_x": {"status": "fail"}}}
        run.rerun_functions(rerun, self.dir, ["//p:t"])
        self.assertEqual(sorted(rerun["functions"]), ["//p:t#test_g", "//q:u#test_x"])
        self.assertEqual(rerun["functions"]["//p:t#test_g"]["status"], "pass")
        run.drop_rerun_targets(rerun, ["//p:t"])
        self.assertEqual(list(rerun["functions"]), ["//q:u#test_x"])

    def test_first_attempt_wins(self):
        fail_xml = self.write("logs/p/t/rerun-S1/fn-test_g/test.xml", GOOD_XML.replace(
            "test_b", "test_g"))
        pass_xml = self.write("logs/p/t/rerun-S2/fn-test_g/test.xml", GOOD_XML.replace(
            "test_a", "test_g"))

        def inv(run_, xml):
            return {"function": "test_g", "filter": "test_g", "run": run_, "k": 0,
                    "status": "fail", "shards": [{"shard": 1, "log": None,
                                                  "xml": os.path.relpath(xml, self.dir)}]}
        rec = {"srcs": [], "invocations": [inv("S2", pass_xml), inv("S1", fail_xml)]}
        rerun = {"targets": {"//p:t": rec}, "functions": {}}
        run.rerun_functions(rerun, self.dir)
        f = rerun["functions"]["//p:t#test_g"]
        self.assertEqual(f["status"], "fail")
        self.assertEqual(f["attempts"], [{"run": "S1", "status": "fail"},
                                         {"run": "S2", "status": "pass"}])


class WrapperTest(Tmp):
    """Runs the --run_under wrapper the way test-setup.sh does (on btrfs, for reflinks)."""

    def test_private_copy_and_exit_code(self):
        prepared = os.path.join(self.dir, "prepared")
        entry = self.write("prepared/content_addressable/sha256/ab/file", "APPLE\n")
        slots = os.path.join(self.dir, "slots")
        os.makedirs(slots)
        log = os.path.join(self.dir, "actions.log")
        wrapper = self.write("wrapper", u.RUN_UNDER_SCRIPT.format(
            mark=u.PATCH_MARK, stamp="S", prepared=prepared, slots=slots, log=log))
        os.chmod(wrapper, 0o755)
        srcdir = os.path.join(self.dir, "runfiles")
        test = self.write("runfiles/_main/pkg/t", "#!/bin/bash\n"
                          "echo \"$0|$*|$REPOSITORY_CACHE\"\n"
                          "echo BANANA > \"$REPOSITORY_CACHE/content_addressable/sha256/ab/file\"\n"
                          "exit 3\n")
        os.chmod(test, 0o755)
        env = dict(os.environ, TEST_SRCDIR=srcdir, TEST_WORKSPACE="_main",
                   TEST_TARGET="//pkg:t", TEST_SHARD_INDEX="0")
        r = subprocess.run([wrapper, "pkg/t", "--x", "y"], env=env, capture_output=True,
                           text=True, cwd=os.path.join(srcdir, "_main"))
        self.assertEqual(r.returncode, 3, r.stderr)
        exe, args, cache = r.stdout.strip().split("|")
        self.assertEqual(exe, test)
        self.assertEqual(args, "--x y")
        self.assertTrue(cache.startswith(slots + "/a."))
        self.assertNotIn("action", cache[len(self.dir):])  # ui_test greps output for it
        self.assertEqual(open(entry).read(), "APPLE\n")  # the prepared file is untouched
        self.assertEqual(os.listdir(slots), [])  # the copy is deleted
        self.assertEqual(open(log).read().split()[:2], ["//pkg:t", "0"])

    def test_read_only_snapshot_gives_a_writable_copy(self):
        prepared = os.path.join(self.dir, "prepared")
        entry = self.write("prepared/content_addressable/sha256/ab/file", "APPLE\n")
        subprocess.run(["chmod", "-R", "a-w", prepared], check=True)
        slots = os.path.join(self.dir, "slots")
        os.makedirs(slots)
        wrapper = self.write("wrapper", u.RUN_UNDER_SCRIPT.format(
            mark=u.PATCH_MARK, stamp="S", prepared=prepared, slots=slots,
            log=os.path.join(self.dir, "actions.log")))
        os.chmod(wrapper, 0o755)
        test = self.write("t", "#!/bin/bash\nset -e\nc=$REPOSITORY_CACHE/content_addressable\n"
                          "mkdir $c/sha256/cd && echo BANANA > $c/sha256/cd/file\n"
                          "echo PEAR > $c/sha256/ab/file\n"
                          "! touch %s/content_addressable/sha256/new 2>/dev/null\n" % prepared)
        os.chmod(test, 0o755)
        r = subprocess.run([wrapper, test], capture_output=True, text=True)
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)
        self.assertEqual(open(entry).read(), "APPLE\n")
        self.assertEqual(os.listdir(os.path.join(prepared, "content_addressable", "sha256")),
                         ["ab"])
        self.assertEqual(os.listdir(slots), [])

    def test_setup_makes_the_snapshot_read_only(self):
        old = (u.REPO_CACHE, u.TEST_CACHES, u.RUN_UNDER)
        u.REPO_CACHE = os.path.join(self.dir, "outer")
        u.TEST_CACHES = os.path.join(self.dir, "caches")
        u.RUN_UNDER = os.path.join(self.dir, "run-under", "repository-cache")
        self.write("outer/content_addressable/sha256/ab/file", "APPLE\n")
        try:
            rc = u.setup_test_cache("S")
            _, prepared, _, _ = u.test_cache_paths("S")
            modes = {os.stat(os.path.join(root, n)).st_mode & 0o222
                     for root, dirs, files in os.walk(prepared) for n in dirs + files}
            self.assertEqual(modes, {0})
            self.assertEqual(rc["prepared_entries"], 1)
            self.assertEqual(u.remove_test_caches("S"), (0, True))
        finally:
            u.REPO_CACHE, u.TEST_CACHES, u.RUN_UNDER = old

    def test_failure_is_reported(self):
        log = os.path.join(self.dir, "actions.log")
        wrapper = self.write("wrapper", u.RUN_UNDER_SCRIPT.format(
            mark=u.PATCH_MARK, stamp="S", prepared=os.path.join(self.dir, "none"),
            slots=self.dir, log=log))
        os.chmod(wrapper, 0o755)
        r = subprocess.run([wrapper, "/bin/true"], capture_output=True, text=True)
        self.assertEqual(r.returncode, 1)
        self.assertIn(run.WRAPPER_ERROR, r.stderr)


class TestSetupTimeoutTest(Tmp):
    """H-1: a timed-out test's own SIGTERM handling runs to its end through the wrapper exactly
    as without it, under the pinned tools/test/test-setup.sh."""

    TEST = """#!/bin/bash
trap 'echo handler start; sleep 2; echo handler done; touch "$MARK"; exit 7' TERM
touch "$STARTED"
sleep 60 &
wait $!
echo "not reached"
"""

    def run_setup(self, use_wrapper):
        import signal
        import time
        sub = "w" if use_wrapper else "d"
        srcdir = os.path.join(self.dir, sub, "runfiles")
        test = self.write(sub + "/runfiles/_main/pkg/t", self.TEST)
        os.chmod(test, 0o755)
        prepared = os.path.join(self.dir, sub, "prepared")
        self.write(sub + "/prepared/content_addressable/sha256/ab/file", "x")
        slots = os.path.join(self.dir, sub, "slots")
        os.makedirs(slots)
        wrapper = self.write(sub + "/wrapper", u.RUN_UNDER_SCRIPT.format(
            mark=u.PATCH_MARK, stamp="S", prepared=prepared, slots=slots,
            log=os.path.join(self.dir, sub, "actions.log")))
        os.chmod(wrapper, 0o755)
        out = os.path.join(self.dir, sub, "out")
        env = {"PATH": "/usr/bin:/bin", "HOME": os.path.join(self.dir, sub),
               "TEST_SRCDIR": srcdir, "RUNFILES_DIR": srcdir, "TEST_WORKSPACE": "_main",
               "TEST_TMPDIR": os.path.join(self.dir, sub, "tmp"),
               "XML_OUTPUT_FILE": os.path.join(out, "test.xml"),
               "TEST_UNDECLARED_OUTPUTS_DIR": os.path.join(out, "undeclared"),
               "TEST_UNDECLARED_OUTPUTS_ANNOTATIONS_DIR": os.path.join(out, "annotations"),
               "TEST_TARGET": "//pkg:t", "MARK": os.path.join(self.dir, sub, "marker"),
               "STARTED": os.path.join(self.dir, sub, "started")}
        setup = os.path.join(u.PRISTINE_SRC, "tools/test/test-setup.sh")
        args = ["bash", setup] + ([wrapper] if use_wrapper else []) + ["pkg/t"]
        p = subprocess.Popen(args, env=env, cwd=os.path.join(self.dir, sub),
                             stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        deadline = time.time() + 30
        while not os.path.exists(env["STARTED"]) and time.time() < deadline:
            time.sleep(0.05)
        self.assertTrue(os.path.exists(env["STARTED"]), "the test did not start")
        p.send_signal(signal.SIGTERM)  # Bazel's timeout: SIGTERM to test-setup.sh
        text, _ = p.communicate(timeout=60)
        return p.returncode, text, os.path.exists(env["MARK"]), os.listdir(slots)

    def test_handler_finishes_through_the_wrapper(self):
        rc_d, text_d, mark_d, _ = self.run_setup(False)
        rc_w, text_w, mark_w, left = self.run_setup(True)
        for text in (text_d, text_w):
            self.assertIn("-- Test timed out at", text)
            self.assertIn("handler start", text)
            self.assertIn("handler done", text)
            self.assertNotIn("not reached", text)
        self.assertEqual((rc_d, mark_d), (7, True))
        self.assertEqual((rc_w, mark_w), (rc_d, mark_d))
        self.assertEqual(left, [])  # the wrapper removed its copy


class CleanupTest(Tmp):
    def test_failed_cleanup_does_not_raise(self):
        stamp = "unit-%d" % os.getpid()
        old_caches, old_rm = u.TEST_CACHES, u._rmtree
        u.TEST_CACHES = os.path.join(self.dir, "caches")
        os.makedirs(os.path.join(u.TEST_CACHES, stamp, "actions", "a.1"))
        self.write("caches/%s/actions.log" % stamp, "//p:t 0 x\n")
        u._rmtree = lambda path, check=True: False
        try:
            os.makedirs(os.path.join(self.dir, "res"))
            got = run.finish_test_cache(os.path.join(self.dir, "res"), stamp)
        finally:
            u.TEST_CACHES, u._rmtree = old_caches, old_rm
        self.assertEqual(got["wrapper_calls"], 1)
        self.assertEqual(got["left_behind"], 1)
        self.assertIn("cleanup_failed", got)


class CheckTest(Tmp):
    def label(self, functions=None, **run_over):
        r = {"stamp": "S", "complete": True, "outer_exit": 3, "oom_kills": 0,
             "repo_cache": {"mode": "per-action reflink copy", "wrapper_errors": 0,
                            "wrapper_calls": 4, "test_attempts": 4},
             "scripts_sha256": {"run": "R", "ut_common.py": "U"},
             "slice_memory": {"delta": {"high": 0, "max": 9, "oom_kill": 0}}}
        r.update(run_over)
        return self.write("l%d/results.json" % len(os.listdir(self.dir)), json.dumps({
            "runs": [r], "functions": functions or {}}))

    def check(self, *args):
        old = compare.committed_sha256
        compare.committed_sha256 = lambda n: {"run": "R", "ut_common.py": "U"}[n]
        out = io.StringIO()
        try:
            with contextlib.redirect_stdout(out):
                rc = compare.check(list(args))
        finally:
            compare.committed_sha256 = old
        return rc, out.getvalue()

    def test_good_label(self):
        self.assertEqual(self.check(self.label(), "--baseline")[0], 0)

    def test_log_pass_fails_c2(self):
        log = self.write("x/test.log", sh_block("test_a", True))
        path = self.label({"//p:t#test_a": {"status": "pass", "source": "log",
                                             "log": os.path.relpath(log, self.dir)}})
        rc, text = self.check(path)
        self.assertEqual(rc, 1)
        self.assertIn("C2 log pass //p:t#test_a", text)

    def test_each_c3_condition(self):
        for over in ({"complete": False}, {"outer_exit": 1}, {"oom_kills": 1},
                     {"test_timeout": 30}, {"scripts_sha256": {"run": "X", "ut_common.py": "U"}},
                     {"repo_cache": {"mode": "per-action reflink copy", "wrapper_errors": 1,
                                     "wrapper_calls": 4, "test_attempts": 4}},
                     {"repo_cache": {"mode": "per-action reflink copy", "wrapper_errors": 0,
                                     "wrapper_calls": 3, "test_attempts": 4}},
                     {"repo_cache": None}):
            self.assertEqual(self.check(self.label(**over))[0], 1, over)

    def test_baseline_needs_a_quiet_slice(self):
        path = self.label(slice_memory={"delta": {"high": 5, "max": 0, "oom_kill": 0}})
        self.assertEqual(self.check(path)[0], 0)
        self.assertEqual(self.check(path, "--baseline")[0], 1)


class SummarizeTest(Tmp):
    def setUp(self):
        super().setUp()
        self.summarize = load_tool("summarize")
        self.summarize.NOT_APPLICABLE = {}
        self.old = (u.RESULTS, u.load_manifest)
        u.RESULTS = self.dir
        u.load_manifest = lambda: {"tests": [
            {"label": "//p:a", "suite": "shell", "tags": [], "srcs": []},
            {"label": "//p:b", "suite": "shell", "tags": [], "srcs": []}]}

    def tearDown(self):
        u.RESULTS, u.load_manifest = self.old
        super().tearDown()

    def label(self, name, b_status, fn_status, cache="per-action reflink copy", flaky=()):
        self.write(name + "/results.json", json.dumps({
            "label": name, "mode": "suite", "binary_sha256": "B", "flaky": list(flaky),
            "runs": [{"stamp": "S", "wall_s": 1, "complete": True, "scripts_sha256": {"run": "R"},
                      "repo_cache": {"mode": cache}}],
            "targets": {"//p:a": {"status": "pass", "shards": []},
                        "//p:b": {"status": b_status, "shards": []}},
            "functions": {"//p:a#test_x": {"status": fn_status}}}))

    def test_lists_come_from_the_given_runs_only(self):
        self.label("r1", "pass", "pass", flaky=["//p:a#test_x"])
        self.label("r2", "fail", "pass")
        self.label("r3", "pass", "pass")
        out_path = os.path.join(self.dir, "v2.json")
        with contextlib.redirect_stdout(io.StringIO()):
            self.summarize.main(["r1", "r2", "r3", "--out", out_path])
        d = json.load(open(out_path))
        self.assertEqual(d["passing"], {"targets": ["//p:a"],
                                        "functions": {"//p:a": ["test_x"]}})
        self.assertEqual(d["flaky"]["targets"], ["//p:b"])
        self.assertEqual(d["flaky"]["functions"], [])
        self.assertEqual({x["runs"][0]["repo_cache"] for x in d["harness"]},
                         {"per-action reflink copy"})

    def test_mixed_harnesses_are_refused(self):
        self.label("r1", "pass", "pass")
        self.label("r2", "pass", "pass", cache=None)
        with self.assertRaises(SystemExit):
            self.summarize.main(["r1", "r2", "--out", os.path.join(self.dir, "v2.json")])


class NotApplicableTest(Tmp):
    """C1: categories.NOT_APPLICABLE in compare, compare check and summarize."""
    NA = {"//p:t#test_c": "needs a JVM", "//p:u#test_x": "needs a JVM"}

    def base(self, extra=None):
        fns = {"//p:t": ["test_a", "test_b", "test_c"], "//p:u": ["test_x"]}
        fns.update(extra or {})
        return self.write("base.json", json.dumps({"passing": {
            "targets": ["//p:t", "//p:u"], "functions": fns}}))

    def new(self, results):
        return self.write("new.json", json.dumps({
            "mode": "suite", "runs": [], "targets": {}, "functions": {}, "results": results}))

    def compare(self, *args):
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            rc = compare.main(list(args))
        return rc, out.getvalue()

    def test_own_class_and_denominators(self):
        rc, text = self.compare(self.base(), self.new({
            "//p:t": "fail", "//p:t#test_a": "pass", "//p:t#test_b": "pass",
            "//p:t#test_c": "fail", "//p:u": "fail", "//p:u#test_x": "fail"}))
        self.assertEqual(rc, 0, text)
        self.assertIn("functions retained 2  lost 0  absent 0  new 0  flaky-in-base 0"
                      "  not-applicable 2", text)
        self.assertIn("2 of 4 baseline functions counted; 2 not applicable", text)
        # //p:u has only listed functions: out of the target denominator; //p:t is judged on
        # test_a and test_b.
        self.assertIn("targets   retained 1  lost 0  absent 0  new 0  flaky-in-base 0"
                      "  not-applicable 1", text)
        self.assertIn("1 of 2 baseline targets counted; 1 not applicable", text)
        self.assertIn("PARTLY-NA //p:t -> fail; retained on its other 2 baseline functions", text)
        self.assertNotIn("N/A ", text)  # only with --all
        self.assertIn("N/A    //p:t#test_c -> fail", self.compare(
            self.base(), self.new({"//p:t#test_c": "fail"}), "--all")[1])

    def test_thousands_in_the_totals_line(self):
        many = {"//p:m": ["test_%04d" % i for i in range(1200)]}
        results = {"//p:m#test_%04d" % i: "pass" for i in range(1200)}
        text = self.compare(self.base(many), self.new(results))[1]
        self.assertIn("1,202 of 1,204 baseline functions counted; 2 not applicable", text)

    def test_target_with_another_failure_is_lost(self):
        rc, text = self.compare(self.base(), self.new({
            "//p:t": "fail", "//p:t#test_a": "pass", "//p:t#test_b": "fail",
            "//p:t#test_c": "fail", "//p:u": "pass", "//p:u#test_x": "pass"}))
        self.assertEqual(rc, 1)
        self.assertIn("LOST   //p:t -> fail", text)
        self.assertIn("LOST   //p:t#test_b -> fail", text)
        self.assertNotIn("test_c -> fail", text)

    def test_target_with_a_failing_new_function_is_lost(self):
        text = self.compare(self.base(), self.new({
            "//p:t": "fail", "//p:t#test_a": "pass", "//p:t#test_b": "pass",
            "//p:t#test_new": "fail", "//p:t#test_win": "skip"}))[1]
        self.assertIn("LOST   //p:t -> fail", text)

    def test_skip_does_not_fail_the_target(self):
        text = self.compare(self.base(), self.new({
            "//p:t": "fail", "//p:t#test_a": "pass", "//p:t#test_b": "pass",
            "//p:t#test_c": "fail", "//p:t#test_win": "skip"}))[1]
        self.assertIn("PARTLY-NA //p:t", text)

    def test_unmeasured_target_stays_absent(self):
        text = self.compare(self.base(), self.new({"//p:t": "not_run"}))[1]
        self.assertIn("ABSENT //p:t\n", text)

    def test_name_missing_from_the_baseline_is_an_error(self):
        base = self.write("b2.json", json.dumps({"passing": {
            "targets": [], "functions": {"//p:t": ["test_a", "test_c"]}}}))
        with self.assertRaises(SystemExit) as e:
            self.compare(base, self.new({}))
        self.assertIn("//p:u#test_x", str(e.exception))

    def test_flaky_name_is_not_in_the_passing_list(self):
        base = self.write("b3.json", json.dumps({
            "passing": {"targets": [], "functions": {"//p:t": ["test_c"], "//p:u": ["test_x"]}},
            "flaky": {"targets": [], "functions": ["//p:t#test_c"]}}))
        with self.assertRaises(SystemExit):
            self.compare(base, self.new({}))

    def test_results_base_is_not_checked(self):
        base = self.write("r.json", json.dumps({
            "mode": "suite", "runs": [], "targets": {}, "functions": {},
            "results": {"//p:t#test_a": "pass", "//p:t#test_c": "fail"}}))
        rc, text = self.compare(base, self.new({"//p:t#test_a": "pass"}))
        self.assertEqual(rc, 0, text)
        self.assertIn("1 of 1 baseline functions counted; 0 not applicable", text)

    def test_listed_name_that_passes_is_a_warning(self):
        text = self.compare(self.base(), self.new({"//p:t#test_c": "pass"}))[1]
        self.assertIn("WARNING //p:t#test_c is listed not applicable but passes", text)
        self.assertNotIn("NEW    //p:t#test_c", text)

    def check(self, functions):
        label = self.write("l/results.json", json.dumps({
            "runs": [{"stamp": "S", "complete": True, "outer_exit": 3, "oom_kills": 0,
                      "repo_cache": {"mode": "per-action reflink copy", "wrapper_errors": 0,
                                     "wrapper_calls": 1, "test_attempts": 1},
                      "scripts_sha256": {"run": "R", "ut_common.py": "U"}}],
            "functions": functions}))
        old = compare.committed_sha256, compare.BASELINE
        compare.committed_sha256 = lambda n: {"run": "R", "ut_common.py": "U"}[n]
        compare.BASELINE = self.base()
        out = io.StringIO()
        try:
            with contextlib.redirect_stdout(out):
                rc = compare.check([label])
        finally:
            compare.committed_sha256, compare.BASELINE = old
        return rc, out.getvalue()

    def test_check_fails_on_a_listed_pass(self):
        rc, text = self.check({"//p:t#test_c": {"status": "pass", "source": "xml"}})
        self.assertEqual(rc, 1)
        self.assertIn("NA NOT MET", text)
        self.assertIn("//p:t#test_c is listed not applicable but passes", text)
        self.assertEqual(self.check({"//p:t#test_c": {"status": "fail"}})[0], 0)

    def test_check_refuses_a_rotten_list(self):
        compare.NOT_APPLICABLE = dict(self.NA, **{"//p:gone#test_y": "x"})
        with self.assertRaises(SystemExit):
            self.check({})

    def test_real_list_is_in_the_committed_baseline(self):
        compare.NOT_APPLICABLE = self.old_na
        passing, flaky, _, _, _, _, _ = compare.load(compare.BASELINE)
        self.assertEqual(compare.stale_not_applicable(passing, flaky), [])
        self.assertEqual(len(self.old_na), 20)
        for name, why in self.old_na.items():
            self.assertRegex(name, r"^//src/test/[\w/]+:\w+#[\w.]+$")
            self.assertTrue(why and why.count(". ") == 0 and not why.endswith("."), name)


class SummarizeNotApplicableTest(Tmp):
    def setUp(self):
        super().setUp()
        self.summarize = load_tool("summarize")
        self.old = (u.RESULTS, u.load_manifest)
        u.RESULTS = self.dir
        u.load_manifest = lambda: {"tests": [
            {"label": "//p:a", "suite": "shell", "tags": [], "srcs": []},
            {"label": "//p:b", "suite": "shell", "tags": [], "srcs": []}]}
        for name in ("r1", "r2"):
            self.write(name + "/results.json", json.dumps({
                "label": name, "mode": "suite", "binary_sha256": "B",
                "runs": [{"stamp": "S", "wall_s": 1, "complete": True,
                          "scripts_sha256": {"run": "R"}, "repo_cache": {"mode": "m"}}],
                "targets": {"//p:a": {"status": "pass", "shards": []},
                            "//p:b": {"status": "pass", "shards": []}},
                "functions": {"//p:a#test_x": {"status": "pass"},
                              "//p:a#test_y": {"status": "pass"},
                              "//p:b#test_z": {"status": "pass"}}}))

    def tearDown(self):
        u.RESULTS, u.load_manifest = self.old
        super().tearDown()

    def test_counts_and_list(self):
        self.summarize.NOT_APPLICABLE = {"//p:a#test_x": "jvm", "//p:b#test_z": "jvm"}
        out = os.path.join(self.dir, "v.json")
        with contextlib.redirect_stdout(io.StringIO()):
            self.summarize.main(["r1", "r2", "--out", out])
        d = json.load(open(out))
        c = d["counts"]["shell"]
        self.assertEqual(c["functions"]["pass"], 3)
        self.assertEqual((c["functions"]["not_applicable"], c["functions"]["pass_counted"]),
                         (2, 1))
        self.assertEqual((c["targets"]["not_applicable"], c["targets"]["pass_counted"]), (1, 1))
        self.assertEqual(d["not_applicable"]["targets"], ["//p:b"])
        self.assertIn("test_x", d["passing"]["functions"]["//p:a"])  # stays in passing

    def test_listed_name_that_does_not_pass_is_refused(self):
        self.summarize.NOT_APPLICABLE = {"//p:a#test_gone": "jvm"}
        with self.assertRaises(SystemExit):
            self.summarize.main(["r1", "r2", "--out", os.path.join(self.dir, "v.json")])


class SlotsTest(Tmp):
    """C2: the per-action copies' directory name reaches test output (--announce_rc)."""

    def test_no_test_greps_for_the_word(self):
        self.assertNotIn("action", u.SLOTS)
        self.assertNotIn("action", u.test_cache_paths("S")[2][len(u.TEST_CACHES):])
        root = os.path.join(u.PRISTINE_SRC, "src/test")
        if not os.path.isdir(root):
            self.skipTest("no pinned source")
        r = subprocess.run(["grep", "-rli", "--", u.SLOTS, root], capture_output=True,
                           text=True)
        self.assertEqual(r.stdout, "")

    def test_old_and_new_directories_are_counted_and_deleted(self):
        old = u.TEST_CACHES
        u.TEST_CACHES = os.path.join(self.dir, "caches")
        try:
            os.makedirs(os.path.join(u.TEST_CACHES, "S1", "actions", "a.1"))
            os.makedirs(os.path.join(u.TEST_CACHES, "S2", "slots", "a.2"))
            os.makedirs(os.path.join(u.TEST_CACHES, "S2", "slots", "a.3"))
            self.assertEqual(u.remove_test_caches(), (3, True))
            self.assertEqual(os.listdir(u.TEST_CACHES), [])
        finally:
            u.TEST_CACHES = old


class TestFilterTest(Tmp):
    """C3: --test-filter is matched the way unittest.bash and absltest read it."""
    SH = {"label": "//p:t", "suite": "shell", "srcs": ["t.sh"]}
    PY = {"label": "//p:p", "suite": "py", "srcs": ["p_test.py"]}
    SH_NAMES = ["test_dump_after", "test_query_after", "test_switch", "test_downloads_toplevel",
                "test_downloads_toplevel_change"]
    PY_NAMES = ["FooTest.testLost_build", "FooTest.testMaterialized", "BarTest.testLost"]

    def test_shell_separator_is_colon(self):
        sel = run.filter_selection
        self.assertEqual(sel(self.SH, "test_dump_after:test_query_after", self.SH_NAMES),
                         ["test_dump_after", "test_query_after"])
        for bad in ("test_dump_after|test_query_after", "test_dump_after,test_query_after",
                    "test_downloads_toplevel$|test_downloads_toplevel_change", "^test_switch$",
                    "test_switch test_dump_after"):
            self.assertEqual(sel(self.SH, bad, self.SH_NAMES), [], bad)

    def test_shell_globs_match_the_whole_name(self):
        sel = run.filter_selection
        self.assertEqual(sel(self.SH, "test_downloads_toplevel", self.SH_NAMES),
                         ["test_downloads_toplevel"])
        self.assertEqual(sel(self.SH, "test_downloads*", self.SH_NAMES),
                         ["test_downloads_toplevel", "test_downloads_toplevel_change"])
        self.assertEqual(sel(self.SH, "switch", self.SH_NAMES), [])
        self.assertEqual(sel(self.SH, "test_s?itch::", self.SH_NAMES), ["test_switch"])
        self.assertIsNone(sel(self.SH, "@(test_switch|test_dump_after)", self.SH_NAMES))

    def test_py_is_whitespace_and_substring(self):
        sel = run.filter_selection
        self.assertEqual(sel(self.PY, "FooTest.testLost_build", self.PY_NAMES),
                         ["FooTest.testLost_build"])
        self.assertEqual(sel(self.PY, "testLost", self.PY_NAMES),
                         ["FooTest.testLost_build", "BarTest.testLost"])
        self.assertEqual(sel(self.PY, "testMaterialized BarTest", self.PY_NAMES),
                         ["FooTest.testMaterialized", "BarTest.testLost"])
        self.assertEqual(sel(self.PY, "*.FooTest.testLost_*", self.PY_NAMES),
                         ["FooTest.testLost_build"])
        self.assertEqual(sel(self.PY, "FooTest.testLost_build:BarTest.testLost", self.PY_NAMES),
                         [])

    def test_check_filter_drops_and_refuses(self):
        old = run.source_functions
        run.source_functions = lambda t: self.SH_NAMES if t is self.SH else self.PY_NAMES
        try:
            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                kept = run.check_filter([self.SH, self.PY], "testLost")
            self.assertEqual(kept, [self.PY])
            self.assertIn("selects none of the 5 test functions of //p:t", out.getvalue())
            with contextlib.redirect_stdout(io.StringIO()), self.assertRaises(SystemExit):
                run.check_filter([self.SH], "test_switch|test_dump_after")
            run.source_functions = lambda t: []
            self.assertEqual(run.check_filter([self.SH], "anything"), [self.SH])
        finally:
            run.source_functions = old

    def test_args_do_not_matter(self):
        # discard_graph_edges_test passes args = ["$(JAVABASE)"] (src/test/shell/integration/
        # BUILD); the filters of the runs i3-b32-dge and -dge2 selected nothing because of
        # their separators, and the ':' form selects the four functions.
        t = {"label": "//src/test/shell/integration:discard_graph_edges_test", "suite": "shell",
             "srcs": ["discard_graph_edges_test.sh"]}
        names = run.source_functions(t)
        if not names:
            self.skipTest("no copy of the pinned source at %s" % u.SRC)
        four = ["test_dump_after_discard_incrementality_data",
                "test_query_after_discard_incrementality_data", "test_switch_back_and_forth",
                "test_clean_after_discard_incrementality_data"]
        for sep in ("|", ","):
            self.assertEqual(run.filter_selection(t, sep.join(four), names), [])
        self.assertEqual(sorted(run.filter_selection(t, ":".join(four), names)), sorted(four))

    def test_found_no_tests(self):
        a = self.write("a/test.log", "** 0 / 0 tests passed. ****\\n** No tests found. *****\\n")
        b = self.write("b/test.log", "** test_x ****\\nPASSED: test_x\\n")
        rel = lambda p: os.path.relpath(p, self.dir)
        self.assertTrue(run.found_no_tests(self.dir, [{"log": rel(a)}, {"log": rel(a)}]))
        self.assertFalse(run.found_no_tests(self.dir, [{"log": rel(a)}, {"log": rel(b)}]))
        self.assertFalse(run.found_no_tests(self.dir, [{"log": None}]))


class DryRunTest(unittest.TestCase):
    def test_dry_run_writes_nothing(self):
        label = "unit-dry-run-%d" % os.getpid()
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            rc = run.main(["--binary", "/bin/true", "--label", label, "--target",
                           "//src/test/shell/bazel:external_integration_test", "--dry-run"])
        self.assertEqual(rc, 0)
        self.assertFalse(os.path.exists(os.path.join(u.RESULTS, label)))
        self.assertFalse(os.path.exists(os.path.join(u.LOCKS, "label-%s.lock" % label)))
        self.assertIn("--run_under=" + u.RUN_UNDER, out.getvalue())
        self.assertNotIn("REPOSITORY_CACHE", out.getvalue())


class MemoryNoteTest(unittest.TestCase):
    def test_text(self):
        mem = {"delta": {"high": 5, "max": 0, "oom_kill": 0}, "jobs_slice_units_at_start": ["a"],
               "delta_local": {"high": 4, "max": 0, "oom_kill": 0}}
        self.assertEqual(run.memory_note_text(mem), "agents' slice over MemoryHigh: high +5"
                         " (slice itself +4); subtree incl. other units: max +0 oom_kill +0;"
                         " 1 other units in the jobs slice at start")
        self.assertEqual(run.memory_note_text(None), "agents' slice memory.events unavailable")


if __name__ == "__main__":
    if sys.argv[1:2] == ["help"]:
        print(__doc__)
        sys.exit(0)
    import warnings
    warnings.filterwarnings("ignore", category=ResourceWarning)  # open().read() as in the tools
    try:
        unittest.main(warnings=False)
    finally:
        if os.path.isdir(WORK) and not os.listdir(WORK):
            os.rmdir(WORK)
