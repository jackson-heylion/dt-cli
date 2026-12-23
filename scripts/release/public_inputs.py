"""公开源码和 Skill 包共用的输入检查。"""
import posixpath
import re
from urllib.parse import unquote

# 会员 Skill 仍在本地独立联调，没有进入 dt-cli 的分发范围。
LOCAL_ONLY_SKILLS = frozenset({'member360-advisor'})

CREDENTIAL_PATTERNS = (
    re.compile(rb'(?i)\bBearer[ \t]+(?:eyJ[A-Za-z0-9_.-]{25,}|[A-Za-z0-9_-]{36,})\b'),
    re.compile(rb'''(?i)["'](?:access_token|refresh_token|api[_-]?key|client[_-]?secret)["']\s*:\s*["'][A-Za-z0-9_./+-]{24,}["']'''),
    re.compile(rb'\bdtp_(?:cli|mgmt)_(?:at|rt)_[A-Za-z0-9_-]{32,}'),
    re.compile(rb'\bmember360-brand-[0-9]+-[0-9]+\.[a-fA-F0-9]{64}\b'),
    re.compile(rb'\b(?:gh[pousr]_[A-Za-z0-9]{36,}|github_pat_[A-Za-z0-9_]{40,})\b'),
    re.compile(rb'-----BEGIN (?:RSA |EC |DSA |OPENSSH |ENCRYPTED )?PRIVATE KEY-----\s+[A-Za-z0-9+/=]{32,}'),
)


def validate_public_content(path: str, content: bytes) -> None:
    if any(pattern.search(content) for pattern in CREDENTIAL_PATTERNS):
        raise SystemExit(f'公开输入包含疑似凭证：{path}')


FENCED = re.compile(r'^\x60{3,}[^\n]*\n.*?^\x60{3,}[ \t]*$', re.MULTILINE | re.DOTALL)
LINK = re.compile(r'\]\(([^\s)]+)(?:\s+"[^"]*")?\)')


def local_links(text):
    for target in LINK.findall(FENCED.sub('', text)):
        path, _, anchor = target.strip('<>').partition('#')
        if not re.match(r'^[a-zA-Z][a-zA-Z0-9+.-]*:', path):
            yield unquote(path.partition('?')[0]), unquote(anchor)


def check_packaged_links(name, text, included):
    """Resolve paths within the delivered tree, never against the developer's checkout."""
    for path, _ in local_links(text):
        if not path:
            continue
        relative = posixpath.normpath(posixpath.join(posixpath.dirname(name), path))
        if relative not in included:
            raise SystemExit(f'引用文件缺失或未分发：{name} -> {path}')
