"""Keep shared workflow pins together, including non-semver revisions."""
import unittest
from pathlib import Path


class SharedActionsGroup(unittest.TestCase):
    def test_shared_revisions_precede_semver_filter(self):
        config = (Path(__file__).resolve().parents[1] / ".github/dependabot.yml").read_text()
        actions = config.split("package-ecosystem: github-actions", 1)[1]
        groups = actions.split("groups:", 1)[1]
        self.assertIn("shared-policy:", groups)
        shared = groups.split("shared-policy:", 1)[1].split("compatible-updates:", 1)[0]
        self.assertIn("applies-to: version-updates", shared)
        self.assertIn('patterns: ["legra-ai/github-actions*"]', shared)
        self.assertNotIn("update-types:", shared)
        self.assertIn("applies-to: security-updates", groups)
