#!/usr/bin/env python3
"""Apply the registered median rule only to nine valid, blinded observations."""
import argparse
import json
from pathlib import Path
import statistics

WEIGHTS = (2, 2, 2, 1, 1, 1, 1)


def summarize(manifest, observations):
    if len(manifest) != 9 or len(observations) != 9:
        raise ValueError("Exactly nine registered and observed runs required")
    mapping = {row["id"]: row["arm"] for row in manifest}
    if len(mapping) != 9 or set(mapping.values()) != {"A", "B", "C"}:
        raise ValueError("Invalid registration")
    ids = {row["id"] for row in observations}
    if ids != set(mapping):
        raise ValueError("Missing, duplicate, or unregistered observation")
    scores = {arm: [] for arm in "ABC"}
    for row in observations:
        # These are coordinator attestations, not an automated isolation proof.
        if row.get("isolation_verified") is not True or row.get("judge_blinded") is not True:
            raise ValueError("Invalid or contaminated run")
        if row.get("preflight_passed") is not True:
            raise ValueError("Preflight not verified")
        if row.get("hard_regression") is not False:
            raise ValueError("Investigate hard regression and re-register")
        items = row["items"]
        if len(items) != len(WEIGHTS) or any(type(x) is not bool for x in items):
            raise ValueError("Each rubric item must have a Boolean result")
        scores[mapping[row["id"]]].append(sum(w for w, passed in zip(WEIGHTS, items) if passed))
    if any(len(values) != 3 for values in scores.values()):
        raise ValueError("Exactly three runs per condition required")
    medians = {arm: statistics.median(values) for arm, values in scores.items()}
    selected = "C"
    for arm in ("B", "A"):
        if medians[arm] >= medians[selected] + 2:
            selected = arm
    return {"scores": scores, "medians": medians,
            "ranges": {arm: [min(values), max(values)] for arm, values in scores.items()},
            "selected": selected}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("manifest", type=Path)
    parser.add_argument("observations", type=Path)
    args = parser.parse_args()
    result = summarize(json.loads(args.manifest.read_text(encoding="utf-8")),
                       json.loads(args.observations.read_text(encoding="utf-8")))
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
