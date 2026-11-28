# CPU time (user + sys, all threads) of `node <main>` runs on one CPU, as the harness's rusage clock counts it.
# usage (Linux / WSL): python3 tests/rusage.py <runs> <input dir> <main.ts> [<main.ts> ...]
# Each main is run alternately so drift hits all alike; prints the median and the trimmed mean of each.
import os, resource, subprocess, sys, tempfile, statistics

runs = int(sys.argv[1])
inp = sys.argv[2]
mains = sys.argv[3:]
out = tempfile.mkdtemp()
env = dict(os.environ, MAKEFUN_INPUT_DIR=inp, MAKEFUN_OUTPUT_DIR=out)
res = {m: [] for m in mains}
for r in range(runs):
    for m in mains:
        before = resource.getrusage(resource.RUSAGE_CHILDREN)
        subprocess.run(['taskset', '-c', '2', 'node', m], env=env, check=True)
        after = resource.getrusage(resource.RUSAGE_CHILDREN)
        res[m].append((after.ru_utime - before.ru_utime + after.ru_stime - before.ru_stime) * 1000)
for m in mains:
    xs = sorted(res[m])
    trim = xs[2:-2] if len(xs) > 6 else xs
    print(f'{m}: cpu ms median {statistics.median(xs):.1f} trimmed mean {statistics.mean(trim):.1f} min {xs[0]:.1f}')
