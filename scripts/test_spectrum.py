#!/usr/bin/env python3
"""Run the standalone visualizer tests with disposable Cargo artifacts."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile

SPECTRUM = Path(__file__).resolve().parents[1] / 'src-tauri' / 'spectrum'


def main(args):
    for arg in args:
        if arg == '--':
            break
        if arg.split('=', 1)[0] in ('--target-dir', '--build-dir', '--config', '--manifest-path'):
            raise SystemExit(f'{arg} can override test isolation. Use cargo test directly instead.')

    with tempfile.TemporaryDirectory(prefix='dictation-spectrum-') as temp:
        root = Path(temp).resolve()
        env = dict(os.environ,
                   TMPDIR=str(root), TMP=str(root), TEMP=str(root),
                   CARGO_TARGET_DIR=str(root / 'target'),
                   CARGO_BUILD_BUILD_DIR=str(root / 'build'),
                   CARGO_PROFILE_TEST_DEBUG='0',
                   CARGO_INCREMENTAL='0')
        return subprocess.run(['cargo', 'test', '--locked', '--lib', *args],
                              cwd=SPECTRUM, env=env).returncode


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
