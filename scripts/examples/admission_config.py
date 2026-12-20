"""Operator-owned routing and policy for a private GitLab intake project."""
import json
import re
from dataclasses import dataclass
from types import MappingProxyType
from typing import Mapping

from forge_http import unique_object
from gitlab_admission import LABEL, instance_url, numeric_id


@dataclass(frozen=True)
class CompanyGroup:
    id: int
    membership: str

    @classmethod
    def parse(cls, value):
        if (not isinstance(value, dict) or set(value) != {"id", "membership"}
                or value["membership"] not in ("direct", "effective")):
            raise ValueError("Choose direct or effective membership for the configured company group.")
        return cls(numeric_id(value["id"]), value["membership"])

    @property
    def members_route(self):
        members = "members" if self.membership == "direct" else "members/all"
        return f"groups/{self.id}/{members}"


@dataclass(frozen=True)
class AdmissionPolicy:
    channel: str
    proof: bool
    independent_confirmation: bool
    group: CompanyGroup | None

    @classmethod
    def parse(cls, value):
        if not isinstance(value, dict) or not set(value) <= {"channel", "group", "proof", "independent_confirmation"}:
            raise ValueError("Invalid channel admission policy.")
        channel = value.get("channel")
        if not isinstance(channel, str) or not re.fullmatch(r"ch:(?:[0-9a-f]{2})+", channel):
            raise ValueError("Each label needs a distinct, full AiRC channel token.")
        proof = value.get("proof", True)
        confirmation = value.get("independent_confirmation", False)
        if type(proof) is not bool or type(confirmation) is not bool:
            raise ValueError("Proof and independent confirmation policy values must be boolean.")
        group = CompanyGroup.parse(value["group"]) if "group" in value else None
        return cls(channel, proof, confirmation, group)


@dataclass(frozen=True)
class IntakeConfig:
    instance: str
    project: int
    reviewers: frozenset[int]
    channels: Mapping[str, AdmissionPolicy]

    @classmethod
    def load(cls, path):
        queue = json.loads(path.read_text(encoding="utf-8"), object_pairs_hook=unique_object)
        fields = {"version", "instance", "intake_project", "reviewers", "channels"}
        if (not isinstance(queue, dict) or set(queue) != fields
                or type(queue["version"]) is not int or queue["version"] != 1):
            raise ValueError("Expected a version 1 intake configuration.")
        reviewers = queue["reviewers"]
        if not isinstance(reviewers, list) or not reviewers:
            raise ValueError("Configure at least one GitLab reviewer.")
        channels = queue["channels"]
        if not isinstance(channels, dict) or not channels:
            raise ValueError("Configure at least one channel for the intake project.")
        policies = {}
        used_channels = set()
        for label, value in channels.items():
            if not LABEL.fullmatch(label):
                raise ValueError("Invalid channel label.")
            policy = AdmissionPolicy.parse(value)
            if policy.channel in used_channels:
                raise ValueError("Each label needs a distinct, full AiRC channel token.")
            used_channels.add(policy.channel)
            policies[label] = policy
        return cls(
            instance_url(queue["instance"]), numeric_id(queue["intake_project"]),
            frozenset(numeric_id(reviewer) for reviewer in reviewers), MappingProxyType(policies),
        )
