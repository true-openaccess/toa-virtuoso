#!/usr/bin/env python3
"""Tests of the analysis runtime: python3 tb/test_tb.py"""

import json
import os
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import analyze_runtime as rt  # noqa: E402

TD = """HEADER
"PSFversion" "1.00"
"analysis type" "td.pss"
TYPE
"sweep" FLOAT DOUBLE PROP(
"key" "sweep"
)
"V" FLOAT DOUBLE PROP(
"units" "V"
)
"I" FLOAT DOUBLE PROP(
"units" "A"
)
SWEEP
"time" "sweep" PROP(
"units" "s"
)
TRACE
"V1:p" "I"
"OUT" "V"
VALUE
"time" 0.0
"V1:p" -1.0
"OUT" 0.0
"time" 1.0
"V1:p" -1.0
"OUT" 1.0
"time" 2.0
"V1:p" -3.0
"OUT" 0.0
END
"""

NOISE = """HEADER
"PSFversion" "1.00"
TYPE
"sweep" FLOAT DOUBLE PROP(
"key" "sweep"
)
"V/sqrt(Hz)" FLOAT DOUBLE PROP(
"units" "V/sqrt(Hz)"
)
"resistor" STRUCT(
"rn" FLOAT DOUBLE PROP(
"units" "V^2/Hz"
)
"total" FLOAT DOUBLE PROP(
"units" "V^2/Hz"
)
) PROP(
"key" "inst"
)
SWEEP
"relative frequency" "sweep" PROP(
"units" "Hz"
)
TRACE
"R0" "resistor"
"out" "V/sqrt(Hz)"
"in" "V/sqrt(Hz)"
VALUE
"relative frequency" 1.0
"R0" (
1.0
2.0
)
"out" 2.0
"in" 1.0
"relative frequency" 3.0
"R0" (
1.0
2.0
)
"out" 2.0
"in" 3.0
END
"""

# A DC operating point and an AC analysis, written as PSF ASCII the way the runtime reads it (the
# layout of a real fd.pss file); not files of a real run of these analyses.
DCOP = """HEADER
"PSFversion" "1.00"
"analysis type" "dc"
TYPE
"V" FLOAT DOUBLE PROP(
"units" "V"
)
"I" FLOAT DOUBLE PROP(
"units" "A"
)
VALUE
"A" "V" 0.9
"B" "V" 0.3
"V0:p" "I" -2.0e-3
"V1:p" "I" 1.0e-3
END
"""

AC = """HEADER
"PSFversion" "1.00"
"analysis type" "ac"
TYPE
"sweep" FLOAT DOUBLE PROP(
"key" "sweep"
)
"V" COMPLEX DOUBLE PROP(
"units" "V"
)
SWEEP
"freq" "sweep" PROP(
"units" "Hz"
)
TRACE
"OUT" "V"
VALUE
"freq" 1.0
"OUT" (3.0 4.0)
"freq" 10.0
"OUT" (0.6 0.8)
END
"""


class Runtime(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp()
        with open(os.path.join(self.dir, "pss.td.pss"), "w") as f:
            f.write(TD)
        with open(os.path.join(self.dir, "pnoise.pnoise"), "w") as f:
            f.write(NOISE)
        rt.SIGNALS.clear()
        rt.ANALYSES.clear()
        rt.ANALYSES.update({"pss": "pss", "pnoise": "pnoise"})
        self.R = rt.Results(self.dir)

    def test_reads_waveforms(self):
        out = rt.vtime(self.R, "pss", "/OUT")
        self.assertEqual(out.x, [0.0, 1.0, 2.0])
        self.assertEqual(out.y, [0.0, 1.0, 0.0])
        cur = rt.itime(self.R, "pss", "/V1/PLUS")
        self.assertEqual(cur.y, [-1.0, -1.0, -3.0])

    def test_calculator_functions(self):
        out = rt.vtime(self.R, "pss", "/OUT")
        self.assertAlmostEqual(rt.integ(out, 0, 2), 1.0)
        self.assertAlmostEqual(rt.integ(out, 0.5, 1.5), 0.75)
        self.assertAlmostEqual(rt.average(out), 0.5)
        self.assertAlmostEqual(rt.cross(out, 0.5, 1, "rising"), 0.5)
        self.assertAlmostEqual(rt.cross(out, 0.5, 1.0, "falling"), 1.5)
        self.assertAlmostEqual(rt.peakToPeak(out + 1), 1.0)
        self.assertAlmostEqual(rt.value(out, 0.25), 0.25)
        self.assertEqual(rt.int_(2.7), 2.0)
        with self.assertRaises(rt.CalcError):
            rt.cross(out, 2.0, 1, "rising")

    def test_dc_ac_and_timing_functions(self):
        with open(os.path.join(self.dir, "dcOp.dc"), "w") as f:
            f.write(DCOP)
        with open(os.path.join(self.dir, "ac.ac"), "w") as f:
            f.write(AC)
        rt.ANALYSES.update({"dc": "dcOp", "ac": "ac"})
        # the operating point: a value each, by net and by terminal
        r = ((rt.VDC(self.R, "/A") - rt.VDC(self.R, "/B")) / (rt.IDC(self.R, "/V0/PLUS") - rt.IDC(self.R, "/V1/PLUS"))) * 2
        self.assertAlmostEqual(r, -400.0)
        with self.assertRaises(rt.PsfError):
            rt.VDC(self.R, "/C")
        # an AC voltage is complex; mag and db (dB20) of it
        v = rt.vfreq(self.R, "ac", "/OUT")
        self.assertEqual(v.x, [1.0, 10.0])
        self.assertAlmostEqual(rt.mag(v).y[0], 5.0)
        self.assertAlmostEqual(rt.dB20(v).y[1], 0.0)
        with self.assertRaises(rt.CalcError):
            rt.vfreq(self.R, "noise", "/OUT")
        # value with ?period: the values each period, over time or over the cycle
        out = rt.vtime(self.R, "pss", "/OUT")
        w = rt.value(out, 0.5, period=0.5, xname="time")
        self.assertEqual(w.x, [0.5, 1.0, 1.5, 2.0])
        self.assertEqual(w.y, [0.5, 1.0, 0.5, 0.0])
        self.assertEqual(rt.value(out, 0.5, period=0.5, xname="cycle").x, [1.0, 2.0, 3.0, 4.0])
        self.assertAlmostEqual(rt.stddev(w), (0.5 / 3) ** 0.5 * 1.0, places=12)
        self.assertAlmostEqual(rt.stddev(rt.Family([1.0, 2.0, 3.0])), 1.0)
        with self.assertRaises(rt.CalcError):
            rt.stddev(rt.Wave([0.0], [1.0]))
        # (the trapezoidal rule on the points 0, 1, 0)
        self.assertAlmostEqual(rt.pow_(rt.integ(rt.pow_(out, 2.0)), 0.5), 1.0)
        # the delay from a crossing of one waveform to a crossing of another
        d = rt.delayMeasure(out, 1 - out, edge1="rising", nth1=1, value1=0.5, edge2="rising", nth2=1, value2=0.5)
        self.assertAlmostEqual(d, 1.0)
        with self.assertRaises(rt.CalcError):
            rt.delayMeasure(out, out, value1=0.5)
        # evidence of a complex waveform: real and imaginary parts
        rt.write_evidence(self.R, self.dir)
        with open(os.path.join(self.dir, "evidence", "ac_OUT.csv")) as f:
            self.assertEqual(f.read(), "x,re,im\n1,3,4\n10,0.6,0.8\n")

    def test_conditions_as_toa_run_writes_them(self):
        # 14.3: the conditions of the record, and each <inst>.<probe> to its full path
        with open(os.path.join(self.dir, "conditions.json"), "w") as f:
            json.dump({"conditions": {"parameters": {"vdd": 1.8}, "options": {"temp": 27}, "models": []},
                       "probes": {"I0.node_p": "I0.toa_dut.x1.INTP"}, "sample": 3}, f)
        self.assertEqual(rt.VAR(self.R, "vdd"), 1.8)
        self.assertEqual(rt.VAR(self.R, "temp"), 27.0)
        self.assertEqual(self.R.candidates("/I0/node_p")[0], "I0.toa_dut.x1.INTP")

    def test_conditions(self):
        with open(os.path.join(self.dir, "conditions.json"), "w") as f:
            json.dump({"parameters": {"VDD": 0.9}, "options": {"temp": 27}}, f)
        self.assertEqual(rt.VAR(self.R, "VDD"), 0.9)
        self.assertEqual(rt.VAR(self.R, "temp"), 27.0)
        with self.assertRaises(rt.CalcError):
            rt.VAR(self.R, "VCM")

    def test_a_sweep_is_a_family(self):
        d = os.path.join(self.dir, "swept")
        os.makedirs(d)
        for i, scale in ((0, 1.0), (1, 3.0)):
            with open(os.path.join(d, "sweep-%03d_pss.td.pss" % i), "w") as f:
                f.write(TD.replace('"OUT" 1.0', '"OUT" %r' % scale))
        R = rt.Results(d)
        out = rt.vtime(R, "pss", "/OUT")
        self.assertIsInstance(out, rt.Family)
        self.assertEqual([w.y for w in out], [[0.0, 1.0, 0.0], [0.0, 3.0, 0.0]])
        self.assertEqual(rt.value(out, 1.0), rt.Family([1.0, 3.0]))
        self.assertEqual(rt.average(rt.value(out, 1.0)), 2.0)
        self.assertEqual(rt.average(rt.int_(rt.value(out + 0.45, 1.0))), 2.0)
        self.assertAlmostEqual(rt.average(rt.cross(out + out, 1.0, 1, "rising")), (0.5 + 1.0 / 6) / 2)
        self.assertEqual(len(R.used), 2)

    def test_one_monte_carlo_sample_is_not_a_family(self):
        # mode each: the results of sample 3 are toaMonteCarlo-003_<analysis>; with the sample
        # in conditions.json they are this run's results, so a metric gives a number
        d = os.path.join(self.dir, "sample-3")
        os.makedirs(d)
        with open(os.path.join(d, "toaMonteCarlo-003_pss.td.pss"), "w") as f:
            f.write(TD)
        with open(os.path.join(d, "conditions.json"), "w") as f:
            json.dump({"conditions": {"parameters": {}}, "probes": {}, "sample": 3}, f)
        R = rt.Results(d)
        out = rt.vtime(R, "pss", "/OUT")
        self.assertIsInstance(out, rt.Wave)
        self.assertEqual(rt.average(rt.value(out, 1.0, period=2.0, xname="time")), 1.0)
        # a batch run's results split by sample keep every sample's file: only its own is read
        with open(os.path.join(d, "toaMonteCarlo-004_pss.td.pss"), "w") as f:
            f.write(TD.replace('"OUT" 1.0', '"OUT" 3.0'))
        self.assertEqual(rt.value(rt.vtime(rt.Results(d), "pss", "/OUT"), 1.0), 1.0)
        # without a sample, the files of the montecarlo statement are a family, as before
        os.remove(os.path.join(d, "conditions.json"))
        self.assertIsInstance(rt.vtime(rt.Results(d), "pss", "/OUT"), rt.Family)

    def test_probes_are_the_nets_of_the_run(self):
        with open(os.path.join(self.dir, "conditions.json"), "w") as f:
            json.dump({"parameters": {}, "probes": {"out_p": "OUT"}}, f)
        rt.SIGNALS["/X/OUTP"] = "X.out_p"
        try:
            self.assertIn("X.OUT", self.R.candidates("/X/OUTP"))
        finally:
            del rt.SIGNALS["/X/OUTP"]

    def test_input_noise(self):
        w = rt.rfInputNoise(self.R, "V**2/Hz", result="pnoise")
        self.assertEqual(w.y, [1.0, 9.0])
        self.assertAlmostEqual(rt.integ(w, 1, 3), 10.0)

    def test_main_writes_metrics_and_evidence(self):
        rt.METRICS = [("area", lambda R: rt.integ(rt.vtime(R, "pss", "/OUT"), 0, 2)),
                      ("bad", lambda R: rt.cross(rt.vtime(R, "pss", "/OUT"), 5, 1, "rising"))]
        out = os.path.join(self.dir, "out")
        self.assertEqual(rt.main(["analyze.py", self.dir, out]), 0)
        with open(os.path.join(out, "metrics.json")) as f:
            self.assertEqual(json.load(f), {"area": 1.0})
        with open(os.path.join(out, "evidence", "index.json")) as f:
            index = json.load(f)
        self.assertIn("bad", index["errors"])
        self.assertEqual(index["evidence"][0]["path"], "evidence/pss_OUT.csv")


if __name__ == "__main__":
    unittest.main()
