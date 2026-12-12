"""Count argument-preparation work on deterministic synthetic traces.

Models the control flow of draw.rs::mesh_window_arguments for eligible
read-only, one-record fallback calls, with allocation always successful.
It does not model GPU time, GPU budget contention, or the Corner proxy.
"""

from dataclasses import dataclass
import argparse

STRIDE = 16
BUFFERS = 4
FALLBACK_TIERS = (4, 8, 16)
FIRST_WINDOW = 2
GROW_TO_MEDIUM = FIRST_WINDOW + FALLBACK_TIERS[0]
GROW_TO_LONG = GROW_TO_MEDIUM + FALLBACK_TIERS[1]
TRACE_LENGTH = 256
# All synthetic reads are far enough from a buffer end for a full window.
REMAINING = 4096


@dataclass
class Call:
    source: int
    address: int
    epoch: int = 0


@dataclass
class Window:
    source: int
    last: int
    step: int = 0
    left: int = 0
    consecutive: int = 0


@dataclass
class Work:
    singles: int = 0
    windows: int = 0
    prepared: int = 0
    reused: int = 0

    @property
    def dispatches(self):
        return self.singles + self.windows

    @property
    def unused(self):
        return self.prepared - self.singles - self.windows - self.reused


def simulate(calls, cap):
    """Count work for fixed depth (1 disables prefetch) or adaptive (None)."""
    if cap is not None and cap < 1:
        raise ValueError("cap must be positive")
    counts, active, epoch = Work(), [], None
    for call in calls:
        if call.epoch != epoch:
            active.clear()
            epoch = call.epoch
        index = next((i for i, win in enumerate(active) if win.source == call.source), None)
        prev = active.pop(index) if index is not None else None
        if len(active) == BUFFERS:
            active.pop(0)
        win = Window(call.source, call.address)
        active.append(win)
        if prev is not None:
            delta = call.address - prev.last
            if prev.left and prev.step and delta > 0 and delta % prev.step == 0:
                passed = delta // prev.step - 1
                if passed < prev.left:
                    win.step = prev.step
                    win.left = prev.left - passed - 1
                    win.consecutive = 0 if passed else min(prev.consecutive + 1, GROW_TO_LONG)
                    counts.reused += 1
                    continue
            if 12 <= delta <= 256 and delta % 4 == 0:
                win.step = delta
                win.consecutive = min(prev.consecutive + 1, GROW_TO_LONG) if delta == prev.step else 1
                if cap is None:
                    # Keep thresholds in sync with draw/mesh_window.rs.
                    adaptive = (FALLBACK_TIERS[2] if win.consecutive >= GROW_TO_LONG
                                else FALLBACK_TIERS[1] if win.consecutive >= GROW_TO_MEDIUM
                                else FALLBACK_TIERS[0] if win.consecutive >= FIRST_WINDOW
                                else 1)
                    records = min(adaptive, REMAINING // delta)
                    should_prepare = records > 1
                else:
                    records = min(cap, REMAINING // delta)
                    should_prepare = delta == prev.step and records > 1
                if should_prepare:
                    win.left = records - 1
                    counts.windows += 1
                    counts.prepared += records
                    continue
        counts.singles += 1
        counts.prepared += 1
    return counts


def scenarios():
    n = TRACE_LENGTH
    # Bursts of four ascending records, then a jump bigger than a window.
    burst = [Call(0, i // 4 * 512 + i % 4 * STRIDE) for i in range(n)]
    # Uniform streams, interleaved round-robin.
    def interleave(streams):
        return [Call(i % streams, i // streams * STRIDE) for i in range(n)]

    return {
        "sequential": interleave(1),
        "bursts-of-four": burst,
        "two-streams": interleave(2),
        "five-streams": interleave(5),
        "epoch-every-eight": [Call(0, i * STRIDE, i // 8) for i in range(n)],
    }


def budget_example():
    """Model the existing clamp's reservation rule for valid 1-D records."""
    cap, cost = 1 << 27, 32

    def accepted(group_counts):
        available = 96  # budget starts at cap - 96
        result = []
        for groups in group_counts:
            charge = groups * cost
            fit = charge <= available
            available -= charge if fit else 0
            result.append(groups if fit else 0)
        return result

    # Both prepared records fit in either reservation order. The second
    # prefetched record is never executed, but its budget is already reserved.
    return cap, accepted([1, 1]), accepted([1, 2, 1])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--caps", metavar="N", type=int, nargs="+", default=[1, 4, 8, 16])
    parser.add_argument("--adaptive", action="store_true", help="include the current 4/8/16 policy")
    parser.add_argument("--budget-example", action="store_true", help="print the separate deterministic clamp example")
    args = parser.parse_args()
    if args.budget_example:
        cap, serial, prefetched = budget_example()
        print(f"cap={cap}; sequential accepted={serial}; prefetched accepted={prefetched} (middle record unused)")
        return
    if any(n < 1 for n in args.caps):
        parser.error("window caps must be positive")
    print("trace,cap,calls,dispatches,prepared,reused,unused")
    for name, calls in scenarios().items():
        for cap in args.caps + ([None] if args.adaptive else []):
            w = simulate(calls, cap)
            label = "adaptive" if cap is None else cap
            print(f"{name},{label},{len(calls)},{w.dispatches},{w.prepared},{w.reused},{w.unused}")


if __name__ == "__main__":
    main()
