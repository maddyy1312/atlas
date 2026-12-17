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


class Reporter:
    def __init__(self, json_output=False, cancel_file=None):
        self.json_output = json_output
        self.cancel_file = Path(cancel_file) if cancel_file else None

    def check(self):
        if self.cancel_file and self.cancel_file.exists():
            raise Cancelled("Tool setup cancelled.")

    def emit(self, stage, message, **extra):
        self.check()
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
        return file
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
    return str(executable.absolute())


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
        return _prepare_locked(args, reporter, cache)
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
    for name in [
        "raster_mesh_depth",
        "raster_cave_intervals",
        "build_small_caves",
        "build_view_mesh",
    ]:
        helper = rasterizers / (name + suffix)
        if helper.is_file():
            continue
        # Source builds (cargo build) have no packaged bin/ helpers; compile
        # them from the checked-in C++ sources when running from a checkout.
        source = resource_root / "tools" / (name + ".cpp")
        compiler = (
            shutil.which("clang++")
            or shutil.which("g++")
            or shutil.which("c++")
            or shutil.which("cl")
        )
        if not source.is_file() or not compiler:
            raise SetupError(
                "Missing packaged terrain helper: "
                + str(helper)
                + ". Source builds need a C++17 compiler (Xcode Command Line "
                "Tools on macOS) so Atlas can build the helpers from tools/."
            )
        reporter.emit("tools", "Building terrain helper " + name + " from source")
        rasterizers.mkdir(parents=True, exist_ok=True)
        if Path(compiler).stem.lower() == "cl":
            command = [compiler, "/nologo", "/std:c++17", "/O2", "/EHsc",
                       str(source), "/Fe:" + str(helper)]
        else:
            command = [compiler, "-O3", "-std=c++17", str(source), "-o", str(helper)]
        run(command, reporter, cache / ("logs/build-" + name + ".log"))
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
            if not fallback.is_file():
                raise SetupError("Building SchemaProbe failed: " + str(fallback))
            schema = fallback
    terrain = (
        Path(args.terrain_probe).expanduser().resolve()
        if getattr(args, "terrain_probe", None)
        else resource_root / "terrain-probe/TerrainProbe.dll"
    )
    # Older packages can still import Mini2; the full-terrain importer reports a missing helper.
    config = dict(
        terrain_probe=str(terrain) if terrain.is_file() else None,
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
