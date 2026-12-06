#!/usr/bin/env python3
"""Package a built iGit binary, completions and license; never publish anything."""
import argparse
import hashlib
from pathlib import Path
import subprocess
import tarfile
import tempfile
import tomllib
import zipfile

TARGETS = {
    'x86_64-unknown-linux-gnu', 'x86_64-unknown-linux-musl',
    'x86_64-pc-windows-msvc', 'x86_64-apple-darwin', 'aarch64-apple-darwin',
}

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--target', required=True, choices=sorted(TARGETS))
    parser.add_argument('--tag', required=True)
    parser.add_argument('--binary', type=Path)
    parser.add_argument('--out', type=Path, required=True)
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    package = tomllib.loads((root / 'Cargo.toml').read_text())['package']
    if args.tag != f"v{package['version']}":
        parser.error('release tag must equal v + Cargo.toml package version')
    executable = 'igit.exe' if 'windows' in args.target else 'igit'
    binary = (args.binary or root / 'target' / args.target / 'release' / executable).resolve(strict=True)
    # Only native targets execute their binary. Cross-built Linux musl artifacts
    # are still packaged, but do not pretend to have passed a native smoke test.
    import platform
    native = ((platform.system() == 'Windows' and args.target == 'x86_64-pc-windows-msvc')
        or (platform.system() == 'Darwin' and args.target == ('aarch64-apple-darwin' if platform.machine() == 'arm64' else 'x86_64-apple-darwin'))
        or (platform.system() == 'Linux' and args.target == 'x86_64-unknown-linux-gnu'))
    args.out.mkdir(parents=True, exist_ok=True)
    basename = f'igit-{args.tag}-{args.target}'
    with tempfile.TemporaryDirectory(prefix='igit-package-') as temporary:
        staging = Path(temporary)
        files = [(binary, executable), (root / 'LICENSE', 'LICENSE'), (root / 'README.md', 'README.md')]
        if native:
            version = subprocess.check_output([str(binary), '--version'], text=True).strip()
            if not version.startswith(f"igit {package['version']}"):
                parser.error(f'binary version does not match package: {version}')
            for shell, name in [('bash', 'igit.bash'), ('zsh', '_igit'), ('fish', 'igit.fish'), ('powershell', 'igit.ps1')]:
                output = subprocess.check_output([str(binary), 'completion', shell])
                path = staging / name
                path.write_bytes(output)
                files.append((path, f'completions/{name}'))
        if executable.endswith('.exe'):
            archive = args.out / f'{basename}.zip'
            with zipfile.ZipFile(archive, 'w', zipfile.ZIP_DEFLATED) as bundle:
                for source, name in files:
                    bundle.write(source, name)
        else:
            archive = args.out / f'{basename}.tar.gz'
            with tarfile.open(archive, 'w:gz') as bundle:
                for source, name in files:
                    bundle.add(source, arcname=name, recursive=False)
    with archive.open('rb') as stream:
        digest = hashlib.file_digest(stream, 'sha256').hexdigest()
    archive.with_name(archive.name + '.sha256').write_text(f'{digest}  {archive.name}\n')
    print(archive)

if __name__ == '__main__':
    main()
