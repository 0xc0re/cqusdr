#!/usr/bin/env python3
"""Tests tools/release.sh with a made-up project and a made-up public repository, both in folders here."""
import os, pathlib, shutil, subprocess, tempfile, unittest

TOOLS = pathlib.Path(__file__).resolve().parent
NAME, EMAIL = "somebody", "somebody@receiver.example"
CLEAN = {name: value for name, value in os.environ.items() if not name.startswith(("GIT_", "RELEASE_"))}
PLANS = "docs/" + "superpowers"


def project(version, heading=None, lock=None):
    return {
        "Cargo.toml": f'[workspace]\nmembers = []\n\n[workspace.package]\nversion = "{version}"\n\n[workspace.dependencies]\nversion = "9"\n',
        "Cargo.lock": f'[[package]]\nname = "cq-proto"\nversion = "7.7.7"\n\n[[package]]\nname = "cq-server"\nversion = "{lock or version}"\n',
        "CHANGELOG.md": f"# Changes\n\n## {heading or version + ', 2026-12-31'}\n\n- New\n\n## 0.0.1\n\n- Old\n",
    }


@unittest.skipUnless((TOOLS / "release.sh").exists(), "the public copy has no release.sh")
class Release(unittest.TestCase):
    def setUp(self):
        self.work = pathlib.Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.work)
        self.repo, self.public, self.tmp, self.home = (self.work / name for name in ("repo", "public.git", "tmp", "home"))
        for folder in (self.repo, self.tmp, self.home):
            folder.mkdir()
        # Hooks and signatures of the user would be in the way, or tell who they are.
        hooks = self.home / "hooks"
        hooks.mkdir()
        for name in ("pre-push", "reference-transaction"):
            (hooks / name).write_text(f"#!/bin/sh\necho x >>{self.home}/ran\nexit 1\n")
            (hooks / name).chmod(0o755)
        (self.home / ".gitconfig").write_text(f"[core]\nhooksPath = {hooks}\n[commit]\ngpgSign = true\n[tag]\ngpgSign = true\n[gpg]\nprogram = /bin/false\n"
                                              "[user]\nname = Zebrafish\nemail = zebrafish@receiver.example\n")
        self.env = {**CLEAN, "HOME": str(self.home), "TMPDIR": str(self.tmp)}
        # What is public so far.
        first = self.work / "first"
        first.mkdir()
        (first / "gone.md").write_text("only there\n")
        self.git(first, "init", "-q", "-b", "main")
        self.commit(first)
        self.git(self.work, "clone", "-q", "--bare", str(first), str(self.public))
        # As on a computer of its own, which has none of the user's.
        self.git(self.public, "config", "core.hooksPath", "/dev/null")
        self.git(self.repo, "init", "-q", "-b", "main")
        self.write({
            **project("0.2.0"), "AGENTS.md": "rules\n", ".gitignore": "/data\n", "scripts/radio.sh": "live=x\n", "tools/licenses.py": "#!/bin/sh\n", "a.md": "a\n",
            f"{PLANS}/plan.md": "a plan, zebrafish\n", **{f"tools/{name}": (TOOLS / name).read_text() for name in ("public-copy.sh", "private-words.py", "release.sh")},
        })
        self.commit(self.repo)
        (self.repo / "data").mkdir()
        (self.repo / "data/private-words.txt").write_text("zebrafish\n")
        self.say(f"# where\nRELEASE_NAME={NAME}\nRELEASE_EMAIL={EMAIL}\nRELEASE_REPOSITORY={self.public}\n")

    def say(self, text):
        (self.repo / "data/release.env").write_text(text)

    def write(self, files):
        for name, text in files.items():
            (self.repo / name).parent.mkdir(parents=True, exist_ok=True)
            (self.repo / name).write_text(text)
            (self.repo / name).chmod(0o755)

    def git(self, folder, *command):
        env = {**CLEAN, "GIT_CONFIG_GLOBAL": "/dev/null", "GIT_CONFIG_SYSTEM": "/dev/null"}
        env |= {f"GIT_{a}_{b}": "made-up@receiver.example" for a in ("AUTHOR", "COMMITTER") for b in ("NAME", "EMAIL")}
        return subprocess.run(["git", "-C", str(folder), *command], capture_output=True, text=True, check=True, env=env).stdout

    def commit(self, folder, passed=True):
        self.git(folder, "add", "-A")
        self.git(folder, "commit", "-qm", "x", "--allow-empty")
        if passed: # as tools/ship.sh notes it
            with (folder / ".git/cqusdr-passed").open("a") as file:
                file.write(self.git(folder, "rev-parse", "HEAD^{tree}"))

    def there(self):
        return self.git(self.public, "for-each-ref")

    def release(self, *args, **env):
        return subprocess.run([str(self.repo / "tools/release.sh"), *args], capture_output=True, text=True, env={**self.env, **env})

    def released(self, *args, **env):
        done = self.release(*args, **env)
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertFalse((self.home / "ran").exists(), "a hook of the user ran")
        return done.stdout

    def refused(self, says, *args, **env):
        before = self.there()
        done = self.release(*(args or ("0.2.0", "--push")), **env)
        self.assertNotEqual(done.returncode, 0, done.stdout)
        self.assertRegex(done.stderr, says)
        self.assertEqual(self.there(), before, "something was sent")
        self.assertEqual(os.listdir(self.tmp), [], "something was left")

    def test_it_sends_one_commit_on_top_and_a_tag(self):
        before = self.git(self.public, "rev-parse", "main").strip()
        said = self.released("0.2.0", "--push")
        self.assertIn("released v0.2.0", said)
        self.assertRegex(said, r"delete mode 100644 gone\.md")
        self.assertEqual(self.git(self.public, "rev-parse", "main^").strip(), before)
        self.assertEqual(self.git(self.public, "rev-parse", "v0.2.0^{commit}"), self.git(self.public, "rev-parse", "main"))
        who = f"{NAME} <{EMAIL}>"
        self.assertEqual(self.git(self.public, "log", "-1", "--format=%an <%ae>|%cn <%ce>|%s|%ai", "main").strip()[:-26], f"{who}|{who}|cqusdr 0.2.0|"[:-1])
        tag = self.git(self.public, "cat-file", "tag", "v0.2.0")
        self.assertIn(f"tagger {who}", tag)
        self.assertIn("+0000", tag)
        for kind in (tag, self.git(self.public, "cat-file", "commit", "main")):
            self.assertNotIn("ebrafish", kind)
            self.assertNotIn("PGP", kind)
        # Exactly what the public copy has.
        copy = self.work / "copy"
        subprocess.run([str(self.repo / "tools/public-copy.sh"), str(copy)], check=True, capture_output=True, env=self.env)
        self.assertEqual(self.git(self.public, "rev-parse", "main^{tree}"), self.git(copy, "rev-parse", "HEAD^{tree}"))
        names = self.git(self.public, "ls-tree", "-r", "--name-only", "main").split()
        self.assertIn("a.md", names)
        self.assertFalse({"gone.md", "tools/release.sh", "tools/public-copy.sh", f"{PLANS}/plan.md"} & set(names), names)
        self.assertEqual(os.listdir(self.tmp), [])
        self.assertEqual(self.git(self.repo, "tag"), "")

        self.refused("v0.2.0 is public already")
        self.write({**project("0.2.1"), "a.md": "b\n"})
        self.commit(self.repo)
        self.released("0.2.1", "--push")
        self.assertEqual(self.git(self.public, "rev-list", "--count", "main"), "3\n")
        self.assertEqual(self.git(self.public, "tag"), "v0.2.0\nv0.2.1\n")

    def test_without_push_nothing_is_sent(self):
        before = self.there()
        said = self.released("0.2.0")
        self.assertEqual(self.there(), before)
        self.assertRegex(said, r"a\.md +\| +1 \+")
        self.assertIn("Nothing was sent", said)
        [left] = self.tmp.iterdir()
        self.assertIn(f"git -C {left}/public show v0.2.0", said)
        self.assertEqual(os.listdir(left), ["public"])
        self.assertIn("cqusdr 0.2.0", self.git(left / "public", "show", "--stat", "v0.2.0"))

    def test_what_isnt_ready(self):
        self.refused("say it like this", "v0.2.0", "--push")
        self.refused("say it like this", "0.2.0", "--force")
        self.refused("say it like this", "0.2.0", "--push", "x")
        self.refused(r"Cargo\.toml has version 0\.2\.0, not 0\.3\.0", "0.3.0", "--push")
        (self.repo / "new.md").write_text("x\n")
        self.refused("commit first")
        (self.repo / "new.md").unlink()
        self.git(self.repo, "checkout", "-q", "-b", "other")
        self.refused("this is other")
        self.git(self.repo, "checkout", "-q", "--detach")
        self.refused("this is no branch")

    def test_a_version_that_is_not_everywhere(self):
        for files, says in (
            (project("0.2.0", heading="0.1.0"), r'begins with "0\.1\.0"'), (project("0.2.0", heading="0.2.0-old"), "begins with"), (project("0.2.0", lock="0.1.0"), r"Cargo\.lock has version 0\.1\.0"),
        ):
            self.write(files)
            self.commit(self.repo)
            self.refused(says)
        self.write(project("0.2.0", heading="0.2.0"))
        self.commit(self.repo)
        self.released("0.2.0", "--push")

    def test_what_has_not_passed_the_checks(self):
        self.write({"a.md": "b\n"})
        self.commit(self.repo, passed=False)
        self.refused("checks have not passed")
        (self.repo / ".git/cqusdr-passed").unlink()
        self.refused("checks have not passed")

    def test_a_private_word(self):
        self.write({"b.md": "a zebrafish\n"})
        self.commit(self.repo)
        self.refused(r"b\.md:1")

    def test_who_and_where_have_to_be_said(self):
        self.say(f"RELEASE_NAME={NAME}\nRELEASE_REPOSITORY={self.public}\n")
        self.refused("RELEASE_EMAIL is neither")
        self.assertIn("released", self.released("0.2.0", "--push", RELEASE_EMAIL="other@receiver.example"))
        self.assertEqual(self.git(self.public, "log", "-1", "--format=%ae", "main"), "other@receiver.example\n")
        self.say("PATH=/x\n")
        self.refused("none of")

    def test_a_public_repository_that_cant_be_reached_or_moved_on(self):
        self.refused("which tags", RELEASE_REPOSITORY=str(self.work / "nowhere"))
        # Somebody else is faster, while the copy is searched.
        other = self.work / "other"
        self.git(self.work, "clone", "-q", str(self.public), str(other))
        theirs = f"unset ${{!GIT_@}}; export GIT_CONFIG_GLOBAL=/dev/null; cd {other} && git -c user.name=x -c user.email=x commit -q --allow-empty -m theirs && git push -q"
        slow = (TOOLS / "public-copy.sh").read_text() + f"\n( {theirs} )\n"
        self.write({"tools/public-copy.sh": slow})
        self.commit(self.repo)
        done = self.release("0.2.0", "--push")
        self.assertNotEqual(done.returncode, 0)
        self.assertIn("nothing was released", done.stderr)
        self.assertEqual(self.git(self.public, "log", "-1", "--format=%s", "main"), "theirs\n")
        self.assertEqual(self.git(self.public, "tag"), "", "the tag went without its commit")


if __name__ == "__main__":
    unittest.main()
