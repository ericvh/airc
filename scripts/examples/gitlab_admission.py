"""GitLab instance scope, project lookup, and intake form fields."""
import json
import os
import re
from dataclasses import dataclass
from urllib.error import HTTPError, URLError
from urllib.parse import quote, urlsplit
from urllib.request import Request, build_opener

from forge_http import NoRedirect, ResponseTooLarge, response_json


CONTACT_FIELD = "My public AiRC contact (paste the Contact from 'airc identity show'):"
ROLE_FIELD = "Requested role (reader or writer):"
TITLE_PREFIX = "AiRC access request for "
LABEL = re.compile(r"[a-zA-Z0-9][a-zA-Z0-9._-]{0,63}")


def numeric_id(value):
    if type(value) is not int or not 0 < value < 2**64:
        raise ValueError("Invalid GitLab ID.")
    return value


def https_url(url):
    if not re.fullmatch(r"[!-~]+", url) or any(ch in url for ch in "?#@\\"):
        raise ValueError("Use a plain HTTPS GitLab URL.")
    parts = urlsplit(url)
    host = parts.netloc.lower()
    if (parts.scheme != "https" or not re.fullmatch(r"[a-z0-9][a-z0-9.-]*(?::[0-9]+)?", host)
            or parts.port == 0):
        raise ValueError("Use a plain HTTPS GitLab URL.")
    path = parts.path.removesuffix("/")
    if path and any(not re.fullmatch(r"[a-zA-Z0-9_][a-zA-Z0-9_.-]*", part) for part in path[1:].split("/")):
        raise ValueError("Invalid GitLab URL path.")
    return "https://" + host, path


def instance_url(url):
    origin, path = https_url(url)
    base = origin + path
    if len(base) > 256:
        raise ValueError("GitLab instance URL exceeds the AiRC forge address limit.")
    return base


@dataclass(frozen=True)
class ProjectLocation:
    instance: str
    repository: str

    @classmethod
    def from_url(cls, url, instance=None):
        origin, path = https_url(url)
        base = origin if instance is None else instance_url(instance)
        canonical = origin + path
        if not canonical.startswith(base + "/"):
            raise ValueError("The intake project must be on the configured GitLab instance.")
        repository = canonical[len(base) + 1:]
        if "/" not in repository:
            raise ValueError("Expected a GitLab project path with its namespace.")
        return cls(base, repository)


@dataclass(frozen=True)
class Project:
    id: int
    web_url: str


def read_project(location, *, private=False):
    project = call(location.instance, "projects/" + quote(location.repository, safe=""))
    if not isinstance(project, dict):
        raise ValueError("GitLab did not return a project object.")
    if private and (project.get("visibility") != "private" or project.get("issues_access_level") == "disabled"
                    or project.get("issues_enabled") is False):
        raise ValueError("The intake must be a private GitLab project with issues enabled.")
    if ProjectLocation.from_url(project["web_url"], location.instance) != location:
        raise ValueError("The lookup returned a different GitLab project.")
    return Project(numeric_id(project["id"]), project["web_url"].rstrip("/"))


def call(instance, route, body=None):
    token = os.environ.get("AIRC_GITLAB_TOKEN")
    trusted = os.environ.get("AIRC_GITLAB_INSTANCE", "")
    if not token or not trusted or instance_url(trusted) != instance:
        raise ValueError("Set AIRC_GITLAB_TOKEN and AIRC_GITLAB_INSTANCE for this exact GitLab instance.")
    headers = {"PRIVATE-TOKEN": token, "Accept": "application/json"}
    data = None
    if body is not None:
        headers["Content-Type"] = "application/json"
        data = json.dumps(body).encode()
    request = Request(f"{instance}/api/v4/{route}", data=data, headers=headers)
    try:
        with build_opener(NoRedirect()).open(request, timeout=25) as response:
            return response_json(response)
    except HTTPError as error:
        raise ValueError(f"GitLab returned HTTP {error.code}. Check the project, account and permissions.") from None
    except (URLError, OSError) as error:
        raise ValueError("GitLab did not return a response.") from error
    except ResponseTooLarge:
        raise ValueError("GitLab response exceeded the local limit.") from None
