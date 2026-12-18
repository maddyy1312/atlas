#!/usr/bin/env python3
"""Prepare app-private extraction dependencies. Never reads the game or its data.

Network access occurs only with --download-tools. Every standalone archive has a
checked-in version and checksum. No administrator access/global install is used.
"""

from __future__ import annotations
import argparse
import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import platform
import shutil
import signal
import stat
import subprocess
import sys
import tarfile
import tempfile
import time
import urllib.parse
import urllib.request
import zipfile

BASE = Path(__file__).resolve().parent
CATALOG = json.loads((BASE / "tool-catalog.json").read_text(encoding="utf-8-sig"))
ALLOWED_HOSTS = {"github.com", "builds.dotnet.microsoft.com", "api.github.com"}


class SetupError(RuntimeError):
    pass


class Cancelled(SetupError):
    pass


def format_duration(seconds):
    """Human duration, mirroring importer/timing.py (bootstrap is standalone)."""
    seconds = max(0.0, float(seconds))
    if seconds < 10:
        return f"{seconds:.1f}s"
    if seconds < 60:
        return f"{seconds:.0f}s"
    if seconds < 3600:
        return f"{int(seconds // 60)}m {int(seconds % 60):02d}s"
    return f"{int(seconds // 3600)}h {int(seconds % 3600 // 60):02d}m"


def helper_needs_build(helper, source):
    """True when a terrain helper is missing or older than its source.

    Source checkouts keep compiled helpers in bin/ across pulls; a
    helper that merely exists can predate the options the importer
    passes it (build_view_mesh rejected --threads with "Unknown mesh
    option" mid-import). Packaged releases ship helpers without the
    C++ sources, so a present helper with no source is trusted.
    """
    if not helper.is_file():
        return True
    if not source.is_file():
        return False
    return source.stat().st_mtime > helper.stat().st_mtime


class Reporter:
    def __init__(self, json_output=False, cancel_file=None):
        self.json_output = json_output
        self.cancel_file = Path(cancel_file) if cancel_file else None
        self.started = time.monotonic()

    def elapsed(self):
        return time.monotonic() - self.started

    def check(self):
        if self.cancel_file and self.cancel_file.exists():
            raise Cancelled("Tool setup cancelled.")

    def emit(self, stage, message, **extra):
        self.check()
        extra.setdefault("elapsed_seconds", round(self.elapsed(), 3))
        record = dict(event="progress", stage=stage, message=message, **extra)
        print(json.dumps(record) if self.json_output else message, flush=True)


class SafeRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        check_url(newurl)
        return super().redirect_request(req, fp, code, msg, headers, newurl)


def check_url(url):
    parsed = urllib.parse.urlparse(url)
    host = (parsed.hostname or "").lower()
    if parsed.scheme != "https" or not (
        host in ALLOWED_HOSTS or host.endswith(".githubusercontent.com")
    ):
        raise SetupError("Refusing a download outside the approved HTTPS tool hosts.")


def hash_matches(path, entry):
    algorithm = "sha512" if "sha512" in entry else "sha256"
    h = hashlib.new(algorithm)
    with Path(path).open("rb") as f:
        for chunk in iter(lambda: f.read(1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest().lower() == entry[algorithm].lower()


# Verify the pinned artifact before installation; incomplete downloads must not become reusable tools.
MAX_DOWNLOAD_BYTES = 1024**3


def download(entry, cache, reporter):
    reporter.check()
    check_url(entry["url"])
    cache = Path(cache)
    cache.mkdir(parents=True, exist_ok=True)
    file = cache / entry["filename"]
    if file.is_file() and hash_matches(file, entry):
        reporter.emit("download", "Reusing cached download " + entry["filename"])
        return file
    download_started = time.monotonic()
    temporary = file.with_suffix(file.suffix + ".part")
    reporter.emit("download", "Downloading " + entry["filename"])
    last_error = None
    for attempt in range(3):
        reporter.check()
        # Resume a partial download when the server honours Range; the
        # checksum still decides whether the result is usable.
        existing = temporary.stat().st_size if temporary.is_file() else 0
        if existing > MAX_DOWNLOAD_BYTES:
            temporary.unlink()
            existing = 0
        headers = {"User-Agent": "Atlas-Setup/1"}
        if existing:
            headers["Range"] = f"bytes={existing}-"
        request = urllib.request.Request(entry["url"], headers=headers)
        try:
            opener = urllib.request.build_opener(SafeRedirect)
            with opener.open(request, timeout=60) as response:
                resumed = existing and getattr(response, "status", 200) == 206
                read = existing if resumed else 0
                total = int(response.headers.get("Content-Length", "0")) + read
                if total > MAX_DOWNLOAD_BYTES:
                    raise SetupError("Tool download exceeds the supported size.")
                last = time.monotonic()
                with temporary.open("ab" if resumed else "wb") as f:
                    while True:
                        reporter.check()
                        chunk = response.read(1024 * 1024)
                        if not chunk:
                            break
                        read += len(chunk)
                        if read > MAX_DOWNLOAD_BYTES:
                            raise SetupError(
                                "Tool download exceeds the supported size."
                            )
                        f.write(chunk)
                        if time.monotonic() - last > 1:
                            reporter.emit(
                                "download",
                                entry["filename"],
                                completed=read,
                                total=total,
                            )
                            last = time.monotonic()
            if not hash_matches(temporary, entry):
                # A complete but wrong file will never become right by
                # resuming; discard it and retry from scratch once more.
                temporary.unlink(missing_ok=True)
                raise SetupError(
                    "Checksum verification failed for " + entry["filename"]
                )
            temporary.replace(file)
            reporter.emit(
                "download",
                "Finished downloading "
                + entry["filename"]
                + " in "
                + format_duration(time.monotonic() - download_started),
            )
            return file
        except Cancelled:
            raise
        except Exception as error:  # network, HTTP and checksum failures retry
            last_error = error
            if attempt < 2:
                reporter.emit(
                    "download",
                    f"Retrying {entry['filename']} after a download error",
                )
                time.sleep(2**attempt)
    raise SetupError(
        f"Downloading {entry['filename']} failed after retries: {last_error}"
    )


# Reject archive members that would escape the app-private extraction directory.
def safe_path(root, name):
    posix = PurePosixPath(name.replace("\\", "/"))
    if (
        posix.is_absolute()
        or ".." in posix.parts
        or any(":" in part for part in posix.parts)
    ):
        raise SetupError("Unsafe path in tool archive: " + name)
    path = root.joinpath(*posix.parts)
    if not path.resolve().is_relative_to(root.resolve()):
        raise SetupError("Archive path escapes destination: " + name)
    return path


# Bound both logical extracted bytes and member counts, including hardlinks.
MAX_UNPACK_BYTES = 2 * 1024**3
MAX_MEMBER_BYTES = 512 * 1024**2
MAX_ARCHIVE_MEMBERS = 100000


def unpack(archive, destination, reporter):
    """Extract bounded data archives, retaining only safe runtime links."""
    destination = Path(destination)
    if destination.is_symlink():
        raise SetupError("Archive destination must not be a link.")
    destination.mkdir(parents=True, exist_ok=True)
    total = count = 0

    def reserve(size):
        nonlocal total, count
        count += 1
        if count > MAX_ARCHIVE_MEMBERS or size < 0 or size > MAX_MEMBER_BYTES:
            raise SetupError(
                "Tool archive exceeds the supported member count or file size."
            )
        total += size
        if total > MAX_UNPACK_BYTES:
            raise SetupError("Tool archive exceeds the unpacked size limit.")

    if zipfile.is_zipfile(archive):
        with zipfile.ZipFile(archive) as z:
            for member in z.infolist():
                reporter.check()
                reserve(member.file_size)
                path = safe_path(destination, member.filename)
                mode = member.external_attr >> 16
                if stat.S_ISLNK(mode):
                    raise SetupError("Unexpected link in ZIP archive.")
                if member.is_dir():
                    path.mkdir(parents=True, exist_ok=True)
                    continue
                path.parent.mkdir(parents=True, exist_ok=True)
                written = 0
                with z.open(member) as source, path.open("wb") as target:
                    while block := source.read(1024 * 1024):
                        reporter.check()
                        written += len(block)
                        if written > member.file_size:
                            raise SetupError(
                                "Archive member exceeds its declared size."
                            )
                        target.write(block)
                if written != member.file_size:
                    raise SetupError("Truncated archive member.")
                if mode & 0o111:
                    path.chmod(path.stat().st_mode | 0o111)
    else:
        if not hasattr(tarfile, "data_filter"):
            raise SetupError(
                "Safe archive extraction requires Python 3.12+ or a supported Python with tarfile.data_filter."
            )
        sizes = {}
        with tarfile.open(archive, "r:*") as tar:
            for member in tar:
                reporter.check()
                path = safe_path(destination, member.name)
                if not (
                    member.isfile()
                    or member.isdir()
                    or member.issym()
                    or member.islnk()
                ):
                    raise SetupError("Unexpected special file in tool archive.")
                size = member.size
                if member.islnk():
                    if member.linkname not in sizes:
                        raise SetupError(
                            "Archive hardlink target must precede the link."
                        )
                    size = sizes[member.linkname]
                reserve(size)
                if member.isfile() or member.islnk():
                    sizes[member.name] = size
                if member.issym() or member.islnk():
                    target = (
                        path.parent if member.issym() else destination
                    ) / member.linkname
                    if Path(
                        member.linkname
                    ).is_absolute() or not target.resolve().is_relative_to(
                        destination.resolve()
                    ):
                        raise SetupError("Archive link escapes destination.")
                tar.extract(member, path=destination, set_attrs=True, filter="data")


def install_archive(entry, cache, target, reporter, marker):
    started = time.monotonic()
    archive = download(entry, cache / "downloads", reporter)
    temporary = target.with_name(target.name + ".installing")
    if temporary.exists():
        shutil.rmtree(temporary)
    temporary.mkdir(parents=True)
    try:
        unpack(archive, temporary, reporter)
        if not any(temporary.rglob(marker)):
            raise SetupError("Downloaded archive did not contain " + marker)
        if target.exists():
            shutil.rmtree(target)
        temporary.replace(target)
    finally:
        if temporary.exists():
            shutil.rmtree(temporary)
    reporter.emit(
        "tools",
        "Finished installing "
        + marker
        + " in "
        + format_duration(time.monotonic() - started),
    )
    return next(target.rglob(marker))


def rid():
    machine = platform.machine().lower()
    architecture = (
        "arm64"
        if machine in ("arm64", "aarch64")
        else "x64"
        if machine in ("x86_64", "amd64")
        else None
    )
    system = {"Darwin": "osx", "Linux": "linux", "Windows": "win"}.get(
        platform.system()
    )
    if architecture is None or system is None:
        raise SetupError(
            "Unsupported operating system/CPU for the pinned extraction tools."
        )
    if system == "win" and architecture == "arm64":
        raise SetupError(
            "The pinned AssetStudio release lacks a Windows ARM64 texture decoder. Use an x64 Atlas/Python/.NET environment under Windows emulation, or provide a compatible custom AssetStudio build."
        )
    return system + "-" + architecture


def command_path(value, default):
    if value:
        path = Path(value).expanduser()
        if path.is_file():
            return str(path.resolve())
        located = shutil.which(value)
        if located:
            return str(Path(located).resolve())
        raise SetupError("Executable does not exist: " + value)
    located = shutil.which(default)
    return str(Path(located).resolve()) if located else None


def environment(dotnet=None):
    env = dict(
        os.environ,
        DOTNET_ROLL_FORWARD="Major",
        DOTNET_CLI_TELEMETRY_OPTOUT="1",
        DOTNET_NOLOGO="1",
    )
    if dotnet:
        env["DOTNET_ROOT"] = str(Path(dotnet).parent)
    return env


def run(command, reporter, log, env=None):
    reporter.check()
    log.parent.mkdir(parents=True, exist_ok=True)
    kwargs = (
        {"start_new_session": True}
        if os.name != "nt"
        else {"creationflags": subprocess.CREATE_NEW_PROCESS_GROUP}
    )
    with log.open("w", encoding="utf-8") as output:
        process = subprocess.Popen(
            [str(x) for x in command],
            stdout=output,
            stderr=subprocess.STDOUT,
            env=env,
            **kwargs,
        )
        try:
            while process.poll() is None:
                reporter.check()
                time.sleep(0.15)
        except BaseException:
            if process.poll() is None:
                if os.name == "nt":
                    subprocess.run(
                        ["taskkill", "/PID", str(process.pid), "/T", "/F"],
                        capture_output=True,
                    )
                else:
                    os.killpg(process.pid, signal.SIGTERM)
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    if os.name != "nt":
                        os.killpg(process.pid, signal.SIGKILL)
                    else:
                        process.kill()
                    process.wait()
            raise
    if process.returncode:
        tail = log.read_text(errors="replace", encoding="utf-8-sig")[-4000:]
        raise SetupError("Tool step failed; log: " + str(log) + "\n" + tail)
    return log.read_text(errors="replace", encoding="utf-8-sig")


def python_ready(python):
    versions = tuple(
        CATALOG["python_packages"][name] for name in ("numpy", "shapely", "Pillow")
    )
    probe = (
        "import sys,numpy,shapely,PIL; assert (3,10)<=sys.version_info[:2]<=(3,13); assert (numpy.__version__,shapely.__version__,PIL.__version__)=="
        + repr(versions)
        + "; print(sys.executable)"
    )
    try:
        return (
            subprocess.run(
                [str(python), "-c", probe], capture_output=True, text=True, timeout=30
            ).returncode
            == 0
        )
    except (OSError, subprocess.TimeoutExpired):
        return False



# --- C++ compiler discovery for source-build terrain helpers -------------
# cl.exe is not on PATH outside a Developer prompt, so a plain PowerShell
# source build used to fail even with Visual Studio Build Tools installed.
# Locate MSVC through vswhere and capture the vcvarsall environment, which
# is what a Developer prompt would have set up.


def vswhere_candidates(env):
    """Standard vswhere.exe locations, best first."""
    roots = [env.get("ProgramFiles(x86)"), env.get("ProgramFiles")]
    found = []
    for root in roots:
        if not root:
            continue
        path = Path(root) / "Microsoft Visual Studio" / "Installer" / "vswhere.exe"
        if path not in found:
            found.append(path)
    return found


def parse_vswhere_output(text):
    """First installation path from `vswhere -property installationPath`."""
    for line in (text or "").splitlines():
        line = line.strip().strip('"')
        if line:
            return line
    return None


def msvc_cl_candidates(install_root, host_arch="x64"):
    """cl.exe paths under a VS install, newest toolset first."""
    tools = Path(install_root) / "VC" / "Tools" / "MSVC"
    if not tools.is_dir():
        return []
    found = []
    for version in sorted(tools.iterdir(), reverse=True):
        for host in (host_arch, "x64", "x86"):
            candidate = version / "bin" / ("Host" + host) / "x64" / "cl.exe"
            if candidate.is_file() and candidate not in found:
                found.append(candidate)
    return found


def parse_set_output(text):
    """Parse `set` output (KEY=VALUE lines) into an environment dict."""
    env = {}
    for line in (text or "").splitlines():
        key, separator, value = line.partition("=")
        if separator and key and " " not in key:
            env[key] = value
    return env


def vcvars_environment(install_root, runner=subprocess.run):
    """Environment vcvarsall.bat x64 would set, or None if unavailable."""
    bat = Path(install_root) / "VC" / "Auxiliary" / "Build" / "vcvarsall.bat"
    if not bat.is_file():
        return None
    try:
        result = runner(
            ["cmd", "/c", f'"{bat}" x64 >nul && set'],
            capture_output=True,
            text=True,
            timeout=120,
        )
    except (OSError, subprocess.TimeoutExpired):
        return None
    if result.returncode != 0:
        return None
    env = parse_set_output(result.stdout)
    return env or None


def windows_sdk_environment(install_root, env):
    """INCLUDE/LIB for direct cl.exe use when vcvarsall capture fails."""
    include = []
    lib = []
    tools = Path(install_root) / "VC" / "Tools" / "MSVC"
    if tools.is_dir():
        for version in sorted(tools.iterdir(), reverse=True):
            if (version / "include").is_dir():
                include.append(str(version / "include"))
                if (version / "lib" / "x64").is_dir():
                    lib.append(str(version / "lib" / "x64"))
                break
    kits = Path(env.get("ProgramFiles(x86)", "")) / "Windows Kits" / "10"
    for kind, sink, parts in (
        ("Include", include, ("ucrt", "shared", "um", "winrt", "cppwinrt")),
        ("Lib", lib, ("ucrt/x64", "um/x64")),
    ):
        base = kits / kind
        if not base.is_dir():
            continue
        for version in sorted(base.iterdir(), reverse=True):
            added = [str(version / part) for part in parts if (version / part).is_dir()]
            if added:
                sink.extend(added)
                break
    if not include or not lib:
        return None
    return {"INCLUDE": os.pathsep.join(include), "LIB": os.pathsep.join(lib)}


def known_vs_roots(env):
    """Well-known Visual Studio install roots when vswhere is absent."""
    roots = []
    for base in (env.get("ProgramFiles"), env.get("ProgramFiles(x86)")):
        if not base:
            continue
        for year in ("2022", "2019"):
            for edition in ("BuildTools", "Community", "Professional", "Enterprise"):
                roots.append(
                    Path(base) / "Microsoft Visual Studio" / year / edition
                )
    return roots


def _msvc_from_install(install_root, env, runner):
    candidates = msvc_cl_candidates(install_root)
    if not candidates:
        return None
    overlay = vcvars_environment(install_root, runner) or windows_sdk_environment(
        install_root, env
    )
    if overlay is None:
        return None
    return str(candidates[0]), overlay


def find_cpp_compiler(system=None, env=None, which=shutil.which, runner=subprocess.run):
    """(compiler, environment overlay) or (None, {}).

    PATH compilers win. On Windows, fall back to MSVC located via
    vswhere (with the vcvarsall environment), a standalone LLVM clang,
    then well-known Visual Studio install roots.
    """
    env = os.environ if env is None else env
    system = platform.system() if system is None else system
    for name in ("clang++", "g++", "c++", "cl"):
        located = which(name)
        if located:
            return located, {}
    if system != "Windows":
        return None, {}
    for vswhere in vswhere_candidates(env):
        if not vswhere.is_file():
            continue
        try:
            result = runner(
                [
                    str(vswhere),
                    "-latest",
                    "-products",
                    "*",
                    "-requires",
                    "Microsoft.VisualStudio.Component.VC.Tools.x86.x64",
                    "-property",
                    "installationPath",
                ],
                capture_output=True,
                text=True,
                timeout=60,
            )
        except (OSError, subprocess.TimeoutExpired):
            continue
        install = parse_vswhere_output(result.stdout) if result.returncode == 0 else None
        if install:
            found = _msvc_from_install(install, env, runner)
            if found:
                return found
    for root in (
        env.get("ProgramFiles"),
        env.get("ProgramFiles(x86)"),
        str(Path(env.get("LOCALAPPDATA", "")) / "Programs") if env.get("LOCALAPPDATA") else None,
    ):
        if not root:
            continue
        clang = Path(root) / "LLVM" / "bin" / "clang++.exe"
        if clang.is_file():
            return str(clang), {}
    for install in known_vs_roots(env):
        if install.is_dir():
            found = _msvc_from_install(install, env, runner)
            if found:
                return found
    return None, {}


def compiler_hint(system=None):
    system = platform.system() if system is None else system
    if system == "Windows":
        return (
            "Source builds need a C++17 compiler: install Visual Studio "
            "Build Tools with the 'Desktop development with C++' workload "
            "(or LLVM clang), so Atlas can build the helpers from tools/."
        )
    if system == "Darwin":
        return (
            "Source builds need a C++17 compiler (Xcode Command Line "
            "Tools) so Atlas can build the helpers from tools/."
        )
    return (
        "Source builds need a C++17 compiler (clang++ or g++) so Atlas "
        "can build the helpers from tools/."
    )


def prepare_python(value, cache, permit_downloads, reporter):
    if value and Path(value).expanduser().is_file():
        base = str(Path(value).expanduser().absolute())
    else:
        base = shutil.which(value) if value else sys.executable
    if not base:
        raise SetupError("Python executable was not found.")
    if value and python_ready(base):
        return base
    venv = cache / "python-env"
    executable = venv / ("Scripts/python.exe" if os.name == "nt" else "bin/python")
    if executable.is_file() and python_ready(executable):
        return str(executable.absolute())
    if python_ready(base) and not permit_downloads:
        return base
    if not permit_downloads:
        raise SetupError(
            "Python needs numpy, Shapely 2 and Pillow. Enable tool downloads to create an app-private environment, or provide a Python 3.10–3.13 environment containing these packages."
        )
    python_started = time.monotonic()
    reporter.emit("python", "Preparing the app-private Python environment")
    # Build beside the existing environment and swap only after pip and the
    # import check succeed, so a failed setup keeps any working environment.
    staging = cache / "python-env.installing"
    if staging.exists():
        shutil.rmtree(staging)
    staging_executable = staging / (
        "Scripts/python.exe" if os.name == "nt" else "bin/python"
    )
    run(
        [base, "-m", "venv", "--clear", str(staging)],
        reporter,
        cache / "logs/python-venv.log",
    )
    requirements = BASE / "python-requirements.lock"
    run(
        [
            str(staging_executable),
            "-m",
            "pip",
            "--isolated",
            "install",
            "--disable-pip-version-check",
            "--index-url",
            "https://pypi.org/simple",
            "--require-hashes",
            "--only-binary=:all:",
            "--no-deps",
            "-r",
            str(requirements),
        ],
        reporter,
        cache / "logs/python-packages.log",
    )
    if not python_ready(staging_executable):
        shutil.rmtree(staging, ignore_errors=True)
        raise SetupError("The installed Python environment failed its import check.")
    if venv.exists():
        shutil.rmtree(venv)
    staging.replace(venv)
    reporter.emit(
        "python",
        "Finished preparing the Python environment in "
        + format_duration(time.monotonic() - python_started),
    )
    return str(executable.absolute())


TERRAIN_PROBE_FILES = {
    "TerrainProbe.dll",
    "TerrainProbe.deps.json",
    "TerrainProbe.runtimeconfig.json",
    "below-zero/TerrainProbe.dll",
    "below-zero/TerrainProbe.deps.json",
    "below-zero/TerrainProbe.runtimeconfig.json",
}


def ensure_terrain_probe(resource_root, cache, download_tools, reporter, explicit=None):
    """Return the Subnautica TerrainProbe.dll, fetching it for source builds.

    Packaged releases ship terrain-probe/ (with below-zero/ beside it).
    Source checkouts have importer/TerrainProbe/ but no published helper, so
    download the pinned, checksum-verified build-tools archive (the same one
    CI packages) into importer/TerrainProbe/published/.
    """
    resource_root = Path(resource_root)
    if explicit:
        terrain = Path(explicit).expanduser().resolve()
        return terrain if terrain.is_file() else None
    packaged = resource_root / "terrain-probe/TerrainProbe.dll"
    source_dir = resource_root / "importer/TerrainProbe"
    published = source_dir / "published/TerrainProbe.dll"
    for candidate in (packaged, published):
        if candidate.is_file() and (
            candidate.parent / "below-zero/TerrainProbe.dll"
        ).is_file():
            return candidate
    if not (source_dir / "TerrainProbe.csproj").is_file():
        # Older packaged release without the helper: Mini2 imports still
        # work and the full-terrain importer reports the missing helper.
        return packaged if packaged.is_file() else None
    if not download_tools:
        raise SetupError(
            "TerrainProbe.dll is missing from this source checkout. Enable "
            "verified tool downloads so Atlas can fetch the pinned "
            "TerrainProbe helper (Subnautica and Below Zero variants), or "
            "publish importer/TerrainProbe into importer/TerrainProbe/published/."
        )
    manifest = json.loads(
        (BASE / "build-tools.json").read_text(encoding="utf-8-sig")
    )
    entry = dict(
        url=(
            "https://github.com/"
            + manifest["repository"]
            + "/releases/download/"
            + manifest["tag"]
            + "/"
            + manifest["asset"]
        ),
        filename=manifest["asset"],
        sha256=manifest["sha256"],
    )
    terrain_started = time.monotonic()
    reporter.emit("tools", "Downloading TerrainProbe helper")
    try:
        archive = download(entry, Path(cache) / "downloads", reporter)
    except SetupError as error:
        raise SetupError(
            "Downloading the TerrainProbe helper failed: " + str(error)
        ) from error
    staging = published.parent.with_name("published.installing")
    shutil.rmtree(staging, ignore_errors=True)
    try:
        with zipfile.ZipFile(archive) as bundle:
            names = {n for n in bundle.namelist() if not n.endswith("/")}
            if names != TERRAIN_PROBE_FILES:
                raise SetupError(
                    "Unexpected contents in the TerrainProbe helper archive."
                )
        unpack(archive, staging, reporter)
        for relative in TERRAIN_PROBE_FILES:
            if not (staging / relative).is_file():
                raise SetupError(
                    "TerrainProbe helper archive is missing " + relative
                )
        published.parent.mkdir(parents=True, exist_ok=True)
        for relative in TERRAIN_PROBE_FILES:
            target = published.parent / relative
            target.parent.mkdir(parents=True, exist_ok=True)
            (staging / relative).replace(target)
    finally:
        shutil.rmtree(staging, ignore_errors=True)
    if not published.is_file() or not (
        published.parent / "below-zero/TerrainProbe.dll"
    ).is_file():
        raise SetupError("Installing the TerrainProbe helper failed.")
    reporter.emit(
        "tools",
        "Finished installing TerrainProbe helper in "
        + format_duration(time.monotonic() - terrain_started),
    )
    return published


def prepare(args, reporter):
    cache = Path(args.tools_dir).expanduser().resolve()
    cache.mkdir(parents=True, exist_ok=True)
    # Two Atlas instances must not race the same tools cache.
    lock = cache / ".setup-lock"
    deadline = time.monotonic() + 600
    while True:
        try:
            lock.mkdir()
            break
        except FileExistsError:
            reporter.check()
            if time.monotonic() > deadline:
                raise SetupError(
                    "Another Atlas setup is using the tools cache. "
                    "Wait for it to finish, or remove " + str(lock) + " if stale."
                )
            time.sleep(0.5)
    try:
        result = _prepare_locked(args, reporter, cache)
        reporter.emit(
            "tools",
            "Finished tool setup in " + format_duration(reporter.elapsed()),
        )
        return result
    finally:
        shutil.rmtree(lock, ignore_errors=True)


def _prepare_locked(args, reporter, cache):
    host = rid()
    reporter.emit("tools", "Checking local extraction tools")
    dotnet = command_path(args.dotnet, "dotnet")
    local_dotnet = cache / "dotnet" / ("dotnet.exe" if os.name == "nt" else "dotnet")
    if not dotnet and local_dotnet.is_file():
        dotnet = str(local_dotnet)
    if not dotnet:
        if not args.download_tools:
            raise SetupError(
                "A .NET 8+ runtime is needed. Enable downloads for an app-private runtime, or install/provide dotnet: https://dotnet.microsoft.com/download/dotnet/8.0"
            )
        dotnet = str(
            install_archive(
                CATALOG["dotnet"]["runtimes"][host],
                cache,
                cache / "dotnet",
                reporter,
                local_dotnet.name,
            )
        )
    runtimes = run(
        [dotnet, "--list-runtimes"],
        reporter,
        cache / "logs/dotnet-runtime.log",
        environment(dotnet),
    )
    majors = []
    for line in runtimes.splitlines():
        if line.startswith("Microsoft.NETCore.App "):
            try:
                majors.append(int(line.split()[1].split(".")[0]))
            except (ValueError, IndexError):
                pass
    if not any(v >= 8 for v in majors):
        raise SetupError("The selected dotnet host has no .NET 8+ runtime.")
    asset = Path(args.assetstudio).expanduser().resolve() if args.assetstudio else None
    if asset and asset.is_dir():
        asset = next(asset.rglob("AssetStudioModCLI.dll"), None)
    target = cache / "assetstudio-0.19.0"
    if asset is None:
        asset = (
            next(target.rglob("AssetStudioModCLI.dll"), None)
            if target.exists()
            else None
        )
    if asset is None or not asset.is_file():
        if not args.download_tools:
            raise SetupError(
                "AssetStudioModCLI.dll is missing. Select an extracted portable CLI folder, or enable verified tool downloads."
            )
        asset = install_archive(
            CATALOG["assetstudio"], cache, target, reporter, "AssetStudioModCLI.dll"
        )
    decoder = (
        asset.parent
        / "runtimes"
        / host
        / "native"
        / (
            "Texture2DDecoderNative.dll"
            if os.name == "nt"
            else "libTexture2DDecoderNative.dylib"
            if platform.system() == "Darwin"
            else "libTexture2DDecoderNative.so"
        )
    )
    if not decoder.is_file():
        raise SetupError(
            "AssetStudio is missing its native texture decoder for "
            + host
            + ". Select the complete portable CLI distribution, not just its DLL."
        )
    run(
        [dotnet, str(asset), "--help"],
        reporter,
        cache / "logs/assetstudio-check.log",
        environment(dotnet),
    )
    python = prepare_python(args.python, cache, args.download_tools, reporter)
    resource_root = BASE.parent
    rasterizers = (
        Path(args.rasterizers).expanduser().resolve()
        if args.rasterizers
        else resource_root / "bin"
    )
    suffix = ".exe" if os.name == "nt" else ""
    compiler = None
    compiler_env = {}
    for name in [
        "raster_mesh_depth",
        "raster_cave_intervals",
        "build_small_caves",
        "build_view_mesh",
    ]:
        helper = rasterizers / (name + suffix)
        # Source builds (cargo build) have no packaged bin/ helpers; compile
        # them from the checked-in C++ sources when running from a checkout.
        # A helper older than its source is rebuilt too: bin/ survives
        # pulls, and a stale helper rejects newer importer options.
        source = resource_root / "tools" / (name + ".cpp")
        if not helper_needs_build(helper, source):
            continue
        stale = helper.is_file()
        if compiler is None:
            compiler, compiler_env = find_cpp_compiler()
        if not source.is_file() or not compiler:
            raise SetupError(
                ("Terrain helper is out of date: " if stale
                 else "Missing packaged terrain helper: ")
                + str(helper)
                + ". "
                + compiler_hint()
            )
        helper_started = time.monotonic()
        reporter.emit(
            "tools",
            ("Rebuilding out-of-date terrain helper " if stale
             else "Building terrain helper ")
            + name
            + " from source",
        )
        rasterizers.mkdir(parents=True, exist_ok=True)
        if Path(compiler).stem.lower() == "cl":
            # Keep the .obj beside the helper; the working directory may
            # not be writable when Atlas is launched from a shortcut.
            command = [compiler, "/nologo", "/std:c++17", "/O2", "/EHsc",
                       str(source), "/Fe:" + str(helper),
                       "/Fo:" + str(helper.with_suffix(".obj"))]
        else:
            # -O3 like the packaged build; -pthread for the view
            # builder's detail-tile workers (a no-op on macOS, required
            # to link std::thread on older glibc).
            command = [
                compiler,
                "-O3",
                "-std=c++17",
                *([] if os.name == "nt" else ["-pthread"]),
                str(source),
                "-o",
                str(helper),
            ]
        run(
            command,
            reporter,
            cache / ("logs/build-" + name + ".log"),
            env={**os.environ, **compiler_env} if compiler_env else None,
        )
        helper.with_suffix(".obj").unlink(missing_ok=True)
        reporter.emit(
            "tools",
            "Finished building terrain helper "
            + name
            + " in "
            + format_duration(time.monotonic() - helper_started),
        )
        if not helper.is_file():
            raise SetupError("Building terrain helper failed: " + str(helper))
    schema = (
        Path(args.schema_probe).expanduser().resolve()
        if args.schema_probe
        else resource_root / "schema-probe/SchemaProbe.dll"
    )
    if not schema.is_file():
        fallback = resource_root / "importer/SchemaProbe/published/SchemaProbe.dll"
        if fallback.is_file():
            schema = fallback
        else:
            # Source builds have no packaged SchemaProbe; publish it from the
            # checked-in project using Mono.Cecil from the AssetStudio tools.
            project = resource_root / "importer/SchemaProbe/SchemaProbe.csproj"
            cecil = next(asset.parent.rglob("Mono.Cecil.dll"), None)
            sdk = None
            for candidate in dict.fromkeys(
                filter(None, [dotnet, shutil.which("dotnet")])
            ):
                try:
                    sdks = run(
                        [candidate, "--list-sdks"],
                        reporter,
                        cache / "logs/dotnet-sdks.log",
                        environment(candidate),
                    )
                except Exception:
                    continue
                if any(
                    line.split(".")[0].isdigit() and int(line.split(".")[0]) >= 8
                    for line in sdks.splitlines()
                    if line.strip()
                ):
                    sdk = candidate
                    break
            if not project.is_file() or cecil is None or sdk is None:
                raise SetupError(
                    "Missing prebuilt SchemaProbe.dll. Source builds need the "
                    ".NET 8 SDK (https://dotnet.microsoft.com/download/dotnet/8.0) "
                    "so Atlas can publish importer/SchemaProbe; packaged "
                    "releases include it prebuilt."
                )
            schema_started = time.monotonic()
            reporter.emit("tools", "Building SchemaProbe from source")
            run(
                [
                    sdk,
                    "publish",
                    str(project),
                    "-c",
                    "Release",
                    "-o",
                    str(fallback.parent),
                    "-p:MonoCecilPath=" + str(cecil),
                ],
                reporter,
                cache / "logs/build-schema-probe.log",
                environment(sdk),
            )
            reporter.emit(
                "tools",
                "Finished building SchemaProbe in "
                + format_duration(time.monotonic() - schema_started),
            )
            if not fallback.is_file():
                raise SetupError("Building SchemaProbe failed: " + str(fallback))
            schema = fallback
    terrain = ensure_terrain_probe(
        resource_root,
        cache,
        args.download_tools,
        reporter,
        getattr(args, "terrain_probe", None),
    )
    config = dict(
        terrain_probe=str(terrain) if terrain else None,
        assetstudio=str(asset),
        dotnet=str(Path(dotnet).resolve()),
        python=python,
        rasterizers=str(rasterizers),
        schema_probe=str(schema),
        platform=host,
    )
    output = cache / "tool-config.json"
    temp = output.with_suffix(".tmp")
    temp.write_text(json.dumps(config, indent=2) + "\n", encoding="utf-8")
    temp.replace(output)
    return dict(event="ready", **config, config_path=str(output))


def parser():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--tools-dir", required=True)
    p.add_argument("--json", action="store_true")
    p.add_argument("--download-tools", action="store_true")
    p.add_argument(
        "--check-only",
        action="store_true",
        help="Check configured/cached tools without downloads or package installation",
    )
    p.add_argument("--assetstudio")
    p.add_argument("--dotnet")
    p.add_argument("--python")
    p.add_argument("--rasterizers")
    p.add_argument("--schema-probe")
    p.add_argument("--terrain-probe")
    p.add_argument("--cancel-file")
    return p


def main():
    args = parser().parse_args()
    if args.check_only:
        args.download_tools = False
    reporter = Reporter(args.json, args.cancel_file)
    try:
        result = prepare(args, reporter)
        print(
            json.dumps(result)
            if args.json
            else "Tools ready: " + result["config_path"],
            flush=True,
        )
        return 0
    except (SetupError, OSError, ValueError, urllib.error.URLError) as error:
        result = dict(
            event="cancelled" if isinstance(error, Cancelled) else "error",
            stage="tools",
            message=str(error),
        )
        print(json.dumps(result) if args.json else str(error), flush=True)
        return 2 if isinstance(error, Cancelled) else 1


if __name__ == "__main__":
    raise SystemExit(main())
