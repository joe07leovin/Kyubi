"""Run the unchanged source probe with the case environment active for metadata too."""
import argparse
import os
from pathlib import Path
import runpy
import tomllib
ROOT=Path(__file__).resolve().parents[3]
if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('case_file');parser.add_argument('--case');parser.add_argument('--binary');args=parser.parse_args()
    case=next(c for c in tomllib.loads(Path(args.case_file).read_text())['case'] if not args.case or c['id']==args.case)
    os.environ.update(case.get('environment',{}))
    runpy.run_path(str(ROOT/'crates/kyubi-source-process/tests/source_probe.py'))['run'](args.case_file,args.case,args.binary)
