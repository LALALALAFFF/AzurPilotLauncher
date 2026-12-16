"""Manual, single-source Git maintenance. No dependencies beyond Python and Git."""
import argparse
import os
from pathlib import Path
import subprocess
import time

ROOT = Path(__file__).resolve().parent
URL = 'https://github.com/LALALALAFFF/AzurPilotLauncher.git'
BRANCH = 'main'
CANDIDATE = 'refs/azurpilot/candidate'
HISTORY = 'refs/azurpilot/history/'


def git(*args):
    env = dict(os.environ, GIT_TERMINAL_PROMPT='0', GIT_ALLOW_PROTOCOL='https',
               GIT_NO_LAZY_FETCH='1', GIT_LFS_SKIP_SMUDGE='1')
    return subprocess.run(['git', '-c', 'http.followRedirects=false',
                           '-c', 'core.hooksPath=' + os.devnull,
                           '-c', 'submodule.recurse=false', *args],
                          cwd=ROOT, env=env, text=True, check=True,
                          stdout=subprocess.PIPE, timeout=300).stdout.strip()


def fetch():
    if git('ls-remote', '--get-url', URL) != URL:
        raise RuntimeError('Git URL rewrite detected')
    git('fetch', '--no-tags', '--no-recurse-submodules', '--no-auto-maintenance',
        URL, '+refs/heads/' + BRANCH + ':' + CANDIDATE)
    return git('rev-parse', CANDIDATE)


def versions():
    return git('for-each-ref', '--sort=-refname', '--format=%(objectname)', HISTORY).splitlines()


def require_clean_checkout():
    if git('status', '--porcelain'):
        raise RuntimeError('请先提交或暂存到 stash，再切换版本')
    branch = git('branch', '--show-current')
    if branch and branch != BRANCH:
        raise RuntimeError('请先切换到 ' + BRANCH)
    return branch


def switch(rollback=None):
    """Keep branch history intact on rollback. Never discard a local edit."""
    lock = Path(git('rev-parse', '--absolute-git-dir')) / 'ap-maintenance.lock'
    lock.touch(exist_ok=False)
    try:
        branch = require_clean_checkout()
        current = git('rev-parse', 'HEAD')
        if rollback is None:
            target = git('rev-parse', '--verify', CANDIDATE + '^{commit}')
            git('merge-base', '--is-ancestor', current, target)
        else:
            choices = [v for v in versions() if v != current]
            if rollback == 'previous' and choices:
                target = choices[0]
            elif rollback in choices:
                target = rollback
            else:
                raise RuntimeError('没有匹配的本地回退记录')
        if current == target:
            return current
        # Never downgrade into an upstream build without the offline policy.
        git('cat-file', '-e', target + ':maintain.py')
        if BRANCH == 'master':
            git('cat-file', '-e', target + ':local_policy.py')
        git('update-ref', HISTORY + str(time.time_ns()), current)
        # CLI switches also need the supervisor's offline dependency reconciliation.
        if BRANCH == 'master' and git('diff', '--name-only', current, target, '--', 'uv.lock', 'pyproject.toml'):
            marker = ROOT / 'config/webui-dependency-sync-pending'
            marker.parent.mkdir(exist_ok=True)
            marker.write_text('pending\n', encoding='utf-8')
        if rollback is None and branch:
            git('merge', '--ff-only', '--no-overwrite-ignore', target)
        else:
            git('checkout', '--detach', '--no-overwrite-ignore', target)
        return target
    finally:
        lock.unlink(missing_ok=True)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('action', choices=['fetch', 'apply', 'list', 'rollback'])
    parser.add_argument('commit', nargs='?', default='previous')
    args = parser.parse_args()
    if args.action == 'fetch':
        print(fetch())
    elif args.action == 'list':
        print('HEAD', git('rev-parse', 'HEAD'))
        for v in dict.fromkeys(versions()):
            print(git('show', '-s', '--format=%H %cs %s', v))
    else:
        print(switch(args.commit if args.action == 'rollback' else None))
