# Releasing a new version

How a new version of AniDock gets from `main` to people's PCs.

## How updates reach people

AniDock doesn't update itself. A release is a page on GitHub
([Releases](https://github.com/Rabinn1011/AniDock/releases)) with the installer and the portable zip
attached, plus a **tag**: a name like `v1.0.1` fixed to one commit, so anyone can see exactly which
code a version was built from.

People update by downloading the new installer and running it over their install. The installer
closes the running dock (the Windows taskbar comes back for a moment), replaces the two exes,
keeps their settings and pins, and starts the new dock. Portable users unzip the new files over
the old ones.

The README's download link points at `/releases/latest`, so it always leads to the newest release.

## Version numbers

`MAJOR.MINOR.PATCH`:

- **Patch** (1.0.0 → 1.0.1): fixes only.
- **Minor** (1.0.1 → 1.1.0): new features; old configs still work.
- **Major** (1.x → 2.0.0): something people must change on their side.

The version is in three files, and all three must match: `Cargo.toml`, `settings/Cargo.toml` and
`setup/Cargo.toml` (the `version = "..."` line near the top). If they don't match, the installer's
build stops with an error saying so. `Cargo.lock` updates by itself on the next build; commit it too.

## Steps

### 1. Bump the version and merge

Change the version in the three files, commit, and merge the branch into `main` as usual.

### 2. Build the files

On `main`, up to date (`git switch main`, `git pull`):

```
powershell -ExecutionPolicy Bypass -File tools\package.ps1
```

It takes a few minutes and puts two files in `dist\`:

- `AniDock-Setup-<version>.exe`: the installer
- `AniDock-<version>-portable.zip`: both exes, LICENSE and README

If it says AniDock is running from `target\release`, exit that dock first (right-click → AniDock →
Exit); a running exe can't be overwritten. An installed AniDock can keep running.

### 3. Try the installer

Run the new installer over your own install. Check the version on its first screen, then that the
dock starts and the change you made works. This is the build people will get, so it's worth a
minute.

### 4. Create the release on GitHub

On the website:

1. **Releases** (right side of the repo page) → **Draft a new release**.
2. **Choose a tag** → type `v1.0.1` → *Create new tag: v1.0.1 on publish*. Leave the target on
   `main`.
3. **Title:** `AniDock 1.0.1`.
4. **Notes:** what changed, in plain words, for people who use the app (not commit messages).
5. Drag the two files from `dist\` into the box at the bottom and wait until both finish uploading.
6. Leave **Set as the latest release** ticked.
7. **Publish release.** Or **Save draft** to finish later: a draft is visible only to you. To
   publish a draft later, open it with the pencil icon; the Publish button is at the bottom of
   that page.

The tag is created when you publish.

Or from a terminal, with the GitHub CLI (`gh`), in one go (`--draft` saves it as a draft instead):

```
gh release create v1.0.1 dist\AniDock-Setup-1.0.1.exe dist\AniDock-1.0.1-portable.zip --target main --title "AniDock 1.0.1" --notes-file notes.md
```

### 5. Check it

Open the release page as a visitor would: both files attached, the notes read right, and the
README's download link lands on it.

## Fixing a mistake

- **Wrong notes or title:** pencil icon on the release → edit → **Update release**.
- **Wrong file:** in the same edit page, delete the file (the ✕ beside it) and drag in the right one.
  CLI: `gh release upload v1.0.1 <file> --clobber` replaces a file of the same name.
- **Built from the wrong code:** don't move the tag; people may already have that version.
  Release a new patch version with the fix instead.
