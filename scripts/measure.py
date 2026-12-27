#!/usr/bin/env python3
import os
import sys
import time


def read_status(pid):
    d = {}
    try:
        with open(f"/proc/{pid}/status") as f:
            for line in f:
                if ":" in line:
                    k, v = line.split(":", 1)
                    d[k.strip()] = v.strip()
    except FileNotFoundError:
        pass
    return d


def read_smaps(pid):
    d = {}
    try:
        with open(f"/proc/{pid}/smaps_rollup") as f:
            for line in f:
                if ":" in line:
                    k, v = line.split(":", 1)
                    d[k.strip()] = v.strip()
    except FileNotFoundError:
        pass
    return d


def read_cpu(pid):
    with open(f"/proc/{pid}/stat") as f:
        parts = f.read().split()
    return (int(parts[13]) + int(parts[14])) / os.sysconf("SC_CLK_TCK")


def threads(pid):
    try:
        return len(os.listdir(f"/proc/{pid}/task"))
    except FileNotFoundError:
        return 0


def kb(value):
    return int(value.split()[0]) if value else 0


def main():
    pid = int(sys.argv[1])
    seconds = float(sys.argv[2]) if len(sys.argv) > 2 else 3.0
    start_cpu = read_cpu(pid)
    start = time.time()
    samples = []
    while time.time() - start < seconds:
        st = read_status(pid)
        sm = read_smaps(pid)
        samples.append(
            {
                "vmrss": kb(st.get("VmRSS")),
                "rssanon": kb(st.get("RssAnon")),
                "rssfile": kb(st.get("RssFile")),
                "vmhwm": kb(st.get("VmHWM")),
                "pss": kb(sm.get("Pss")),
                "pss_anon": kb(sm.get("Pss_Anon")),
                "threads": threads(pid),
            }
        )
        time.sleep(0.25)
    elapsed = time.time() - start
    cpu = read_cpu(pid) - start_cpu
    last = samples[-1] if samples else {}
    peak = {k: max(s[k] for s in samples) for k in samples[0]} if samples else {}
    print(
        f"pid={pid} elapsed={elapsed:.2f}s cpu={cpu:.3f}s cpu%={100 * cpu / elapsed:.2f} "
        f"vmrss={last.get('vmrss')}KB rssanon={last.get('rssanon')}KB rssfile={last.get('rssfile')}KB "
        f"pss={last.get('pss')}KB pss_anon={last.get('pss_anon')}KB vmhwm={last.get('vmhwm')}KB "
        f"peak_rss={peak.get('vmrss')}KB peak_anon={peak.get('rssanon')}KB peak_pss={peak.get('pss')}KB "
        f"threads={last.get('threads')}"
    )


if __name__ == "__main__":
    main()
