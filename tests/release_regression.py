import hashlib
import json
import os
import pathlib
import shutil
import socket
import subprocess
import sys
import tempfile
import time
import urllib.request

import psutil

TARGET = os.environ['TARGET']
PREVIOUS = os.environ['PREVIOUS_VERSION']
EXPECTED = os.environ['EXPECTED_VERSION']
REPOSITORY = os.environ['GITHUB_REPOSITORY']
RESULTS = pathlib.Path('regression-results').resolve()
WINDOWS = sys.platform == 'win32'
MACOS = sys.platform == 'darwin'
SUFFIX = '.exe' if WINDOWS else ''


def run(*args, timeout=180):
    print('+', *args, flush=True)
    options = {'creationflags': subprocess.CREATE_NO_WINDOW} if WINDOWS else {}
    result = subprocess.run([str(arg) for arg in args], stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                            timeout=timeout, text=True, errors='replace', **options)
    if result.returncode != 0:
        print(result.stdout, flush=True)
        result.check_returncode()
    return result.stdout.strip()


def download(tag, name, directory):
    destination = directory / name
    url = f'https://github.com/{REPOSITORY}/releases/download/{tag}/{name}'
    for suffix in ('', '.sha256'):
        request = urllib.request.Request(url + suffix, headers={'User-Agent': 'release-regression'})
        with urllib.request.urlopen(request, timeout=120) as response:
            (directory / (name + suffix)).write_bytes(response.read())
    expected = (directory / (name + '.sha256')).read_text().split()[0]
    assert hashlib.sha256(destination.read_bytes()).hexdigest() == expected, f'Checksum mismatch: {name}'
    print(f'Checksum verified: {tag}/{name}', flush=True)
    return destination


def portable(tag, binary, directory):
    asset = download(tag, f'{binary}-{TARGET}{SUFFIX}', directory)
    executable = directory / (binary + SUFFIX)
    asset.rename(executable)
    executable.chmod(0o755)
    return executable


def version(executable, expected):
    actual = run(executable, '--version')
    print(actual)
    assert actual.split()[-1] == expected.removeprefix('v'), actual


def latest_release():
    url = f'https://api.github.com/repos/{REPOSITORY}/releases/latest'
    headers = {'User-Agent': 'release-regression'}
    token = os.environ.get('GH_TOKEN')
    if token:
        headers['Authorization'] = 'Bearer ' + token
    request = urllib.request.Request(url, headers=headers)
    with urllib.request.urlopen(request, timeout=30) as response:
        latest = json.load(response)['tag_name']
    assert latest == EXPECTED, f'Updater uses latest release {latest}, expected {EXPECTED}'


def cli(directory):
    latest_release()
    executable = portable(PREVIOUS, 'codex-proxy', directory)
    version(executable, PREVIOUS)
    print(run(executable, '--check-update'))
    print(run(executable, '--update', timeout=240))
    version(executable, EXPECTED)
    current = run(executable, '--check-update')
    assert 'up to date' in current, current
    print('PASS: portable CLI upgrade')


def http_json(url, key=None):
    headers = {'x-api-key': key} if key else {}
    request = urllib.request.Request(url, headers=headers)
    with urllib.request.urlopen(request, timeout=2) as response:
        return json.load(response)


def wait_for(description, predicate, timeout=90):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        try:
            result = predicate()
            if result:
                return result
        except (OSError, psutil.Error):
            pass
        time.sleep(0.5)
    raise AssertionError(f'Timed out: {description}')


def data_directory():
    if WINDOWS:
        root = pathlib.Path(os.environ['LOCALAPPDATA'])
    elif MACOS:
        root = pathlib.Path.home() / 'Library/Application Support'
    else:
        root = pathlib.Path(os.environ.get('XDG_DATA_HOME', pathlib.Path.home() / '.local/share'))
    return root / 'CodexCliProxy2Claude'


def configure(auto_update, auto_start_service):
    data = data_directory()
    data.mkdir(parents=True, exist_ok=True)
    with socket.socket() as listener:
        listener.bind(('127.0.0.1', 0))
        port = listener.getsockname()[1]
    key = 'ci-regression-test'
    config = {'host': '127.0.0.1', 'port': port, 'key': key, 'codex': sys.executable,
              'model': None, 'concurrency': 4, 'timeout': 10}
    (data / 'config.json').write_text(json.dumps(config), encoding='utf-8')
    preferences = {'language': 'English', 'theme': 'Light', 'auto_update': auto_update,
                   'launch_at_login': False, 'silent_start': False,
                   'auto_start_service': auto_start_service}
    (data / 'desktop-preferences.json').write_text(json.dumps(preferences), encoding='utf-8')
    return f'http://127.0.0.1:{port}', key


def health(base, expected):
    result = http_json(base + '/health')
    return result['status'] == 'ok' and result['version'] == expected.removeprefix('v')


def processes(executable, service):
    matches = []
    for process in psutil.process_iter(['exe', 'cmdline']):
        try:
            path = process.info['exe']
            args = process.info['cmdline'] or []
            if path and os.path.normcase(os.path.realpath(path)) == os.path.normcase(os.path.realpath(executable)) and ('--serve' in args) == service:
                matches.append(process)
        except (psutil.NoSuchProcess, psutil.AccessDenied):
            continue
    return matches


def stop_processes(executable, service=False):
    targets = processes(executable, service)
    for process in targets:
        try:
            process.terminate()
        except psutil.NoSuchProcess:
            pass
    _, alive = psutil.wait_procs(targets, timeout=10)
    for process in alive:
        process.kill()


def start(executable, *args):
    options = {'creationflags': subprocess.CREATE_NO_WINDOW} if WINDOWS else {}
    return subprocess.Popen([str(executable), *args], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, **options)


def unregister_service():
    if WINDOWS:
        script = "$ErrorActionPreference='Stop'; $t=Get-ScheduledTask | Where-Object { $_.TaskName -eq 'CodexCliProxy2Claude' }; if ($t) { if ($t.State -eq 'Running') { Stop-ScheduledTask -TaskName $t.TaskName }; Unregister-ScheduledTask -TaskName $t.TaskName -Confirm:$false }; exit 0"
        run('powershell.exe', '-NoProfile', '-NonInteractive', '-Command', script)
    elif MACOS:
        target = f'gui/{os.getuid()}/com.codexcliproxy.claude'
        subprocess.run(['launchctl', 'bootout', target], check=False, capture_output=True)
        (pathlib.Path.home() / 'Library/LaunchAgents/com.codexcliproxy.claude.plist').unlink(missing_ok=True)
    else:
        subprocess.run(['systemctl', '--user', 'disable', '--now', 'codex-cli-proxy.service'], check=False, capture_output=True)
        config_root = pathlib.Path(os.environ.get('XDG_CONFIG_HOME', pathlib.Path.home() / '.config'))
        (config_root / 'systemd/user/codex-cli-proxy.service').unlink(missing_ok=True)
        subprocess.run(['systemctl', '--user', 'daemon-reload'], check=False, capture_output=True)


def package_asset():
    if WINDOWS:
        return f'codex-proxy-setup-{TARGET}.exe'
    extension = 'dmg' if MACOS else 'deb'
    return f'codex-proxy-{TARGET}.{extension}'


def install_package(asset, directory):
    if WINDOWS:
        installed = directory / 'installed'
        print(run(asset, '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', f'/DIR={installed}', timeout=180))
        return installed
    if MACOS:
        mount = directory / 'mount'
        mount.mkdir(exist_ok=True)
        print(run('hdiutil', 'attach', '-readonly', '-nobrowse', '-mountpoint', mount, asset))
        try:
            installed = directory / 'Codex Proxy.app'
            print(run('ditto', mount / 'Codex Proxy.app', installed))
            print(run('codesign', '--verify', '--deep', '--strict', installed))
            return installed / 'Contents/MacOS'
        finally:
            print(run('hdiutil', 'detach', mount))
    print(run('sudo', 'apt-get', 'install', '-y', asset, timeout=240))
    return pathlib.Path('/usr/bin')


def package(directory, candidate_assets=None):
    installed = None
    desktop_exe = None
    tags = (EXPECTED,) if candidate_assets is not None else (PREVIOUS, EXPECTED)
    try:
        for tag in tags:
            assets = directory / tag
            assets.mkdir()
            if candidate_assets is None:
                asset = download(tag, package_asset(), assets)
            else:
                asset = assets / package_asset()
                shutil.copy2(candidate_assets / asset.name, asset)
                checksum = (candidate_assets / (asset.name + '.sha256')).read_text().split()[0]
                assert hashlib.sha256(asset.read_bytes()).hexdigest() == checksum, asset.name
                print(f'Checksum verified: candidate {tag}/{asset.name}')
            installed = install_package(asset, directory)
            executable = installed / ('codex-proxy' + SUFFIX)
            desktop_exe = installed / ('codex-proxy-desktop' + SUFFIX)
            assert desktop_exe.is_file(), desktop_exe
            version(executable, tag)
            base, key = configure(False, False)
            process = start(desktop_exe, '--serve')
            try:
                wait_for(f'installed service {tag}', lambda: health(base, tag))
                assert http_json(base + '/metrics', key)['active'] == 0
                print(f'PASS: installed desktop service {tag}')
            finally:
                process.terminate()
                process.wait(timeout=15)
    finally:
        if installed is not None:
            if WINDOWS:
                uninstaller = installed / 'unins000.exe'
                if uninstaller.is_file():
                    print(run(uninstaller, '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART'))
                    assert not (installed / 'codex-proxy.exe').exists()
            elif not MACOS:
                print(run('sudo', 'apt-get', 'remove', '-y', 'codex-cli-proxy'))
                assert not pathlib.Path('/usr/bin/codex-proxy').exists()
    print('PASS: package installation and version replacement')


def desktop(directory):
    latest_release()
    executable = portable(PREVIOUS, 'codex-proxy-desktop', directory)
    if WINDOWS:
        mesa_directory = pathlib.Path(os.environ['CI_MESA_DIR'])
        assert (mesa_directory / 'opengl32.dll').is_file()
        for library in mesa_directory.glob('*.dll'):
            shutil.copy2(library, directory / library.name)
        os.environ['GALLIUM_DRIVER'] = 'llvmpipe'
    expected_asset = download(EXPECTED, f'codex-proxy-desktop-{TARGET}{SUFFIX}', directory)
    expected_digest = hashlib.sha256(expected_asset.read_bytes()).hexdigest()
    base, key = configure(False, True)
    window_manager = None
    process = None
    try:
        unregister_service()
        if not WINDOWS and not MACOS:
            window_manager = start('openbox')
        with (RESULTS / 'desktop-output.log').open('wb') as log:
            process = subprocess.Popen([str(executable)], stdout=log, stderr=subprocess.STDOUT,
                                       **({'creationflags': subprocess.CREATE_NO_WINDOW} if WINDOWS else {}))
        def original_service_ready():
            assert process.poll() is None, f'Desktop exited with code {process.returncode}'
            return health(base, PREVIOUS)

        wait_for('desktop startup and registered service', original_service_ready, timeout=90)
        initial_service = wait_for('original service PID', lambda: processes(executable, True))[0].pid
        print(f'Original desktop PID={process.pid}, service PID={initial_service}')
        assert http_json(base + '/metrics', key)['active'] == 0
        preferences_path = data_directory() / 'desktop-preferences.json'
        preferences = json.loads(preferences_path.read_text())
        preferences['auto_update'] = True
        preferences_path.write_text(json.dumps(preferences), encoding='utf-8')

        def upgraded():
            try:
                return hashlib.sha256(executable.read_bytes()).hexdigest() == expected_digest and health(base, EXPECTED)
            except OSError:
                return False

        wait_for('desktop binary update and service recovery', upgraded, timeout=300)
        wait_for('desktop process restart', lambda: any(p.pid != process.pid for p in processes(executable, False)))
        new_service = wait_for('updated service PID', lambda: processes(executable, True))[0].pid
        assert new_service != initial_service
        assert http_json(base + '/metrics', key)['active'] == 0
        print(f'PASS: desktop updater restarted application and restored service PID={new_service}')
        print(run('cargo', 'test', '--locked', '--features', 'desktop', '--target', TARGET,
                  '--lib', 'service::regression_tests::configuration_lifecycle', '--', '--ignored',
                  '--exact', '--nocapture', timeout=240))
        assert health(base, EXPECTED)
        assert http_json(base + '/metrics', key)['active'] == 0
        print('PASS: unchanged configuration, changed configuration, and rollback')
    finally:
        if not WINDOWS and not MACOS:
            for command in (['systemctl', '--user', 'status', 'codex-cli-proxy.service', '--no-pager'],
                            ['journalctl', '--user', '-u', 'codex-cli-proxy.service', '--no-pager', '-n', '100']):
                result = subprocess.run(command, capture_output=True, text=True, timeout=15)
                print(result.stdout, result.stderr, flush=True)
        log = RESULTS / 'desktop-output.log'
        if log.exists():
            print(log.read_text(errors='replace'), flush=True)
        stop_processes(executable)
        unregister_service()
        stop_processes(executable, service=True)
        if window_manager is not None:
            window_manager.terminate()
            window_manager.wait(timeout=10)
        error_log = data_directory() / 'service-error.log'
        if error_log.exists():
            shutil.copy2(error_log, RESULTS / 'service-error.log')


def main():
    mode = sys.argv[1]
    assert mode in ('cli', 'package', 'desktop', 'candidate'), mode
    assert os.environ.get('GITHUB_ACTIONS') == 'true', 'Run release acceptance on a disposable GitHub Actions runner'
    RESULTS.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='codex-proxy-regression-') as temp:
        directory = pathlib.Path(temp)
        if mode == 'candidate':
            package(directory, pathlib.Path('release-assets').resolve())
        else:
            {'cli': cli, 'package': package, 'desktop': desktop}[mode](directory)
    (RESULTS / (mode + '.txt')).write_text(f'PASS {TARGET} {PREVIOUS} -> {EXPECTED}' + chr(10), encoding='utf-8')


if __name__ == '__main__':
    main()
