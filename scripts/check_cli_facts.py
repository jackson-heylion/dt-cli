#!/usr/bin/env python3
"""核验命令树、运行元数据与 Skill 版本事实；只读，不登录或发行。"""
import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess
import sys
import tomllib

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / 'scripts/release'))
from package_skill import resource_files, validate_references
from public_inputs import LOCAL_ONLY_SKILLS, local_links, validate_public_content
from index import version as parse_version

SHELL_FENCE = re.compile(r'^\x60{3,}(?:sh|bash|zsh|shell)[ \t]*\n(.*?)^\x60{3,}[ \t]*$', re.MULTILINE | re.DOTALL)
CLI_LINE = re.compile(r'^\s*(?:dt-cli|<launcher>)\s+(.+)$')


def compatible_minimum(minimum, current):
    # 根命令在0.8.0引入；独立业务Skill无需随兼容的CLI补丁版本重新发行。
    return (0, 8, 0) <= parse_version(minimum) <= parse_version(current)


def invoke(binary, *args):
    result = subprocess.run([str(binary), *args], capture_output=True, text=True, check=True)
    value = json.loads(result.stdout)
    if not value.get('ok'):
        raise ValueError('CLI offline fact query failed')
    return value['data']


def git_output(*args):
    return subprocess.check_output(['git', *args], cwd=ROOT)


def changed_tickets(base):
    """只复核本次触及的工单目录；同目录依赖可能因被引用票删除而失效。"""
    if not (ROOT / '.git').exists():
        return []
    if not re.fullmatch(r'HEAD|[a-f0-9]{40}', base):
        raise ValueError('Expected a commit SHA or HEAD')
    if base == '0' * 40:  # 新分支没有旧树。
        return sorted((ROOT / '.scratch').glob('*/issues'))
    spec = '.scratch/*/issues/*'
    names = git_output('diff', '--name-only', '-z', '--no-renames', base, '--', spec)
    names += git_output('ls-files', '--others', '--exclude-standard', '-z', '--', spec)
    return sorted({(ROOT / path).parent for path in names.decode().split('\0') if path})


def check_staged():
    if not (ROOT / '.git').exists():
        return
    names = git_output('diff', '--cached', '-z', '--name-only', '--diff-filter=ACMR')
    for name in names.decode().split('\0'):
        if not name:
            continue
        if any(name.startswith(f'skills/{skill}/') for skill in LOCAL_ONLY_SKILLS):
            raise SystemExit('本地独立 Skill 不可暂存。')
        validate_public_content(name, git_output('show', ':' + name))
    if subprocess.run(['git', 'diff', '--cached', '--check'], cwd=ROOT, capture_output=True).returncode:
        raise SystemExit('暂存差异含空白或冲突标记，请在本地检查 git diff --cached --check。')


def check(binary, base='HEAD'):
    check_staged()
    version = invoke(binary, 'version')
    help_data = invoke(binary, 'help')
    expected = tomllib.loads((ROOT / 'Cargo.toml').read_text())['package']['version']
    if version['cliVersion'] != expected:
        raise ValueError('Running version differs from source version')
    facts = {key: help_data[key] for key in ('version', 'sourceVersion', 'commands')}
    encoded = json.dumps(facts, ensure_ascii=False, separators=(',', ':'), sort_keys=True).encode()
    if hashlib.sha256(encoded).hexdigest() != version['catalogDigest']:
        raise ValueError('Help definition differs from build command facts')
    commands = {row['command']: row['parameters'] for row in facts['commands']}
    if {'dt-cli call', 'dt-cli writes dispatch', 'dt-cli manage apply'} - commands.keys():
        raise ValueError('Current root commands missing')
    problems = []
    for directory in sorted((ROOT / 'skills').iterdir()):
        if directory.is_symlink():
            raise SystemExit('不分发符号链接目录。')
        if not directory.is_dir() or directory.name in LOCAL_ONLY_SKILLS:
            continue
        problems.extend(check_skill(directory, expected, commands))
    for document in (ROOT / 'README.md', ROOT / 'docs/public/README.md',
                     ROOT / 'docs/platform-cli.md', *sorted((ROOT / 'docs/guides').glob('*.md'))):
        if document.is_file():
            problems.extend(check_examples(document, commands))
    for folder in ('docs/agents', 'docs/architecture', 'docs/adr', 'docs/guides',
                   'ops/skills', 'tests/platform_multi_role_e2e'):
        for document in sorted((ROOT / folder).rglob('*.md')):
            problems.extend(check_links(document))
            if folder != 'docs/guides':
                problems.extend(check_examples(document, commands))
    for relative in ('.workbuddy/memory/MEMORY.md', 'CONTEXT.md', 'GLOSSARY.md', 'AGENTS.md', 'README.md', 'docs/public/README.md', 'docs/platform-cli.md',
                     'docs/release-and-pilot.md', 'docs/dt-cli-agent-requirements.md', 'PRODUCT.md', 'DESIGN.md',
                     '.impeccable/surface.md', 'tests/fixtures/platform-records/README.md',
                     'docs/plans/system-api-access/approval-round-1.md'):
        document = ROOT / relative
        if document.is_file():
            problems.extend(check_links(document, ROOT if relative == 'docs/public/README.md' else document.parent))
    for folder in changed_tickets(base):
        problems.extend(check_tickets(folder))
    if problems:
        raise SystemExit('\n'.join(problems))
    print(json.dumps({'sourceVersion': expected, 'runningVersion': version['cliVersion'],
                      'commandDefinitions': len(commands), 'skillVersionsVerified': True,
                      'localOnlySkills': sorted(LOCAL_ONLY_SKILLS & {p.name for p in (ROOT / 'skills').iterdir()}),
                      'publicStableVerified': False}, ensure_ascii=False))


def check_skill(directory, expected, commands):
    if any((directory / name).is_symlink() for name in ('scripts', 'agents', 'SKILL.md')):
        raise SystemExit('不分发符号链接。')
    config_file = directory / 'scripts/distribution.json'
    if not config_file.is_file():
        return [f'Missing Skill distribution: {directory.name}']
    config = json.loads(config_file.read_bytes())
    entry_text = (directory / 'SKILL.md').read_text(encoding='utf-8')
    match = re.search(r'^\s+version: "([^"]+)"', entry_text, re.M)
    parse_version(config['skillVersion'])
    if not match or match[1] != config['skillVersion']:
        return [f'Skill entry and distribution versions differ: {directory.name}']
    if not compatible_minimum(config['minimumCliVersion'], expected):
        return [f'Skill minimum is incompatible with current root commands: {directory.name}']
    prose_minimum = re.search(r'至少\s*([0-9]+\.[0-9]+\.[0-9]+)', entry_text)
    problems = []
    if prose_minimum and prose_minimum[1] != config['minimumCliVersion']:
        problems.append(f'Skill prose minimum differs from distribution: {directory.name}')
    requirements = directory / 'scripts/requirements.json'
    if requirements.is_file():
        dependencies = json.loads(requirements.read_bytes())
        if dependencies['minimumCliVersion'] != config['minimumCliVersion']:
            problems.append(f'Skill requirements differ from distribution: {directory.name}')
        required_skills = dependencies.get('requiredSkills', [])
        if 'dt-cli' not in required_skills or any(
                not re.fullmatch(r'[a-z0-9-]+', name) or name in LOCAL_ONLY_SKILLS or
                not (ROOT / 'skills' / name / 'SKILL.md').is_file() for name in required_skills):
            problems.append(f'Invalid required Skill: {directory.name}')
        base_skill = json.loads((ROOT / 'skills/dt-cli/scripts/distribution.json').read_bytes())
        if parse_version(dependencies['minimumDtCliSkillVersion']) > parse_version(base_skill['skillVersion']):
            problems.append(f'Required dt-cli Skill version unavailable: {directory.name}')
        groups = dependencies.get('environments', [dependencies])
        if not groups or len({group['environment'] for group in groups}) != len(groups):
            problems.append(f'Invalid or duplicate Skill environment: {directory.name}')
        for group in groups:
            operations = group['operations']
            identities = {(op['systemId'], op['alias']) for op in operations}
            if len(identities) != len(operations) or not identities:
                problems.append(f'Duplicate or empty Skill operation list: {directory.name}')
            for op in operations:
                versions = [op['minimumOperationVersion'], *op.get('minimumOperationVersionByEnvironment', {}).values()]
                if (not op['systemId'] or not op['alias'] or op['effect'] not in {'READ', 'WRITE'}
                        or any(type(v) is not int or v < 1 for v in versions)):
                    problems.append(f'Invalid Skill operation requirements: {directory.name}')
    files = resource_files(directory)
    validate_references(directory, files)
    for document in files:
        if not document.is_file():
            problems.append(f'Missing Skill package file: {document}')
            continue
        validate_public_content(document.relative_to(ROOT).as_posix(), document.read_bytes())
        if document.suffix != '.md':
            continue
        if re.search(r'(?:dt-cli|<launcher>)\s+platform\s+(?:login|call|jobs|writes|manage)',
                     document.read_text(encoding='utf-8')):
            problems.append(f'Retired CLI prefix in Skill: {document.relative_to(ROOT)}')
        problems.extend(check_examples(document, commands))
        problems.extend(check_links(document))
    return problems


def check_examples(document, commands):
    text = document.read_text(encoding='utf-8')
    problems = []
    for raw in re.findall(r'^\x60{3}json\n(.*?)^\x60{3}$', text, re.MULTILINE | re.DOTALL):
        if 'templates' in document.parts and re.fullmatch(r'\s*\{\{[^{}]+\}\}\s*', raw):
            continue  # 尚未填入的完整业务正文，不是 JSON 示例。
        try:
            parsed = json.loads(raw)
        except json.JSONDecodeError as error:
            problems.append(f'Invalid JSON example: {document} ({error})')
            continue
        if isinstance(parsed, dict) and isinstance(parsed.get('calls'), list):
            for call in parsed['calls']:
                args = call.get('argv', []) if isinstance(call, dict) else []
                if isinstance(call, dict) and call.get('cli'):
                    if not isinstance(args, list) or len(args) < 2 or not all(isinstance(v, str) for v in args):
                        problems.append(f'Invalid CLI batch example: {document}')
                    else:
                        problems.extend(check_arguments(args[1:], commands, str(document)))
    for block in SHELL_FENCE.finditer(text):
        first = text.count('\n', 0, block.start(1)) + 1
        # 引号及占位符内的内容不当成选项。
        lines = re.sub(r'\\\n', ' ', block[1]).splitlines()
        for number, line in enumerate(lines, first):
            example = CLI_LINE.match(line)
            if not example:
                continue
            arguments = re.sub(r"""<[^>]*>|"[^"]*"|'[^']*'|[ \t]+#.*$""", ' VALUE ', example[1])
            problems.extend(check_arguments(arguments.split(), commands, f'{document}:{number}'))
    return problems


def check_arguments(args, commands, location):
    start = next((i for i, value in enumerate(args) if value.startswith('-')), len(args))
    command = ' '.join(['dt-cli', *args[:start]])
    if command not in commands:
        return [f'Unknown CLI command: {location} ({command})']
    parameters = {p['name']: p for p in commands[command]}
    flags = {arg.split('=', 1)[0] for arg in args[start:] if arg.startswith('--')}
    problems = [f'Unknown CLI option: {location} ({command} {flag})'
                for flag in sorted(flags - parameters.keys() - {'--help'})]
    for name, param in parameters.items():
        if name in flags and flags.intersection(param.get('conflicts', [])):
            problems.append(f'Conflicting CLI options: {location} ({command} {name})')
        if param.get('required') and name not in flags and '--help' not in flags:
            problems.append(f'Missing required CLI option: {location} ({command} {name})')
    return problems


TICKET_STATES = {'needs-triage', 'needs-info', 'ready-for-agent', 'ready-for-human',
                 'wontfix', 'claimed', 'resolved', 'done'}


def check_tickets(folder):
    problems = []
    tickets = {}
    dependencies = []
    for path in sorted(folder.glob('*.md')):
        name = re.fullmatch(r'([0-9]{2,})-[a-z0-9-]+', path.stem)
        if not name or name[1] in tickets or int(name[1]) == 0:
            problems.append(f'Invalid or duplicate ticket number: {path}')
            continue
        tickets[name[1]] = path
        header = path.read_text(encoding='utf-8').replace('**', '').splitlines()[:12]
        status = [line.removeprefix('Status:').strip() for line in header if line.startswith('Status:')]
        if len(status) != 1 or status[0] not in TICKET_STATES:
            problems.append(f'Invalid ticket status: {path}')
        for line in header:
            if line.startswith('Blocked by:'):
                # 旧票允许自然语言阻塞条件，只把明确的编号列表当成本目录引用。
                value = line.removeprefix('Blocked by:').strip()
                if re.fullmatch(r'[0-9]+(?:[,、] *[0-9]+)*', value):
                    for number in re.split(r'[,、] *', value):
                        dependencies.append((path, number))
    for path, number in dependencies:
        if number not in tickets or path == tickets[number]:
            problems.append(f'Invalid ticket dependency: {path} -> {number}')
    return problems


def check_links(document, base=None):
    text = document.read_text(encoding='utf-8')
    problems = []
    for path, anchor in local_links(text):
        candidate = ((base or document.parent) / path).resolve() if path else document
        if not candidate.is_relative_to(ROOT) or not candidate.exists():
            problems.append(f'Missing repository reference: {document.relative_to(ROOT)} ({path})')
        elif anchor and candidate.suffix == '.md':
            headings = re.findall(r'^#{1,6} +(.+)$', candidate.read_text(encoding='utf-8'), re.M)
            slugs = {re.sub(r'[^\w -]', '', h.lower()).replace(' ', '-') for h in headings}
            if anchor not in slugs:
                problems.append(f'Missing heading: {document.relative_to(ROOT)} ({path}#{anchor})')
    return problems


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary', type=Path, default=ROOT / 'target/debug/dt-cli')
    parser.add_argument('--changes-since', default='HEAD', help='工单变更基线，默认检查工作区和暂存区')
    args = parser.parse_args()
    check(args.binary.resolve(), args.changes_since or 'HEAD')
