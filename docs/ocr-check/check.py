"""Compare the eight tab-separated tables as text. Requires only Python 3.8+."""

import argparse
from pathlib import Path

HERE = Path(__file__).resolve().parent


def rows(text):
    return [line.split("\t") for line in text.splitlines()]


def compare(folder, verbose=False):
    """Count exact matches at each expected address. Extra cells are separate."""
    good = total = blanks = kept = extra = missing = 0
    truth = (HERE / "truth.txt").read_text(encoding="utf-8")
    for item in truth.split("#\t")[1:]:
        info, body = item.split("\n", 1)
        name = info.split("\t")[0]
        expected = rows(body)
        actual = rows((folder / (name + ".tsv")).read_text(encoding="utf-8-sig"))
        for r, row in enumerate(expected):
            found = actual[r] if r < len(actual) else []
            for c, value in enumerate(row):
                got = found[c] if c < len(found) else None
                total += 1
                good += got == value
                missing += got is None
                blanks += value == ""
                kept += got == value == ""
                if verbose and got != value:
                    address = chr(ord("A") + c) + str(r + 1)
                    print(f"{name} {address}: expected {value!r}, got {got!r}")
            extra += max(0, len(found) - len(row))
        extra += sum(len(row) for row in actual[len(expected):])
    print(f"{folder.name}: {good}/{total} exact, {kept}/{blanks} blanks,"
          f" {missing} missing, {extra} extra")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folders", nargs="*", type=Path,
                        help="Folders containing table-00.tsv through table-07.tsv")
    parser.add_argument("-v", "--verbose", action="store_true", help="Print mismatches")
    args = parser.parse_args()
    for path in args.folders or sorted((HERE / "observed").iterdir()):
        if path.is_dir():
            compare(path, args.verbose)
        else:
            parser.error(f"Missing folder: {path}")
