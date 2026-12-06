//go:build unix

package main

import (
	"archive/tar"
	"compress/gzip"
	"io"
	"io/fs"
	"os"
	"os/exec"
	"path/filepath"
	"reflect"
	"slices"
	"strings"
	"testing"
)

// The release workflow's Build archive step, run with go and git stubbed, writes the archive install.sh and
// atm update read: atm first, then every file of the repository's share/atm under share/atm, and nothing else.
func TestReleaseArchivesCarryTheInstalledTexts(t *testing.T) {
	names, files := archiveEntries(t, buildReleaseArchive(t))
	if len(names) == 0 || names[0] != "atm" {
		t.Fatalf("archive entries %v, want atm first", names)
	}
	want := []string{"atm"}
	if err := fs.WalkDir(os.DirFS(filepath.Join("..", "..")), "share/atm", func(p string, d fs.DirEntry, err error) error {
		if err == nil && d.Type().IsRegular() {
			want = append(want, p)
		}
		return err
	}); err != nil {
		t.Fatal(err)
	}
	slices.Sort(want)
	slices.Sort(files)
	if !reflect.DeepEqual(files, want) {
		t.Fatalf("archive files %v, want %v", files, want)
	}
}

// buildReleaseArchive runs the Build archive step in a temp checkout holding the repository's share and returns
// the archive's path. COPYFILE_DISABLE=1 stops macOS tar from writing an AppleDouble `._<name>` entry before
// each file carrying an extended attribute such as com.apple.provenance, which xattr -c cannot remove.
func buildReleaseArchive(t *testing.T) string {
	t.Helper()
	var script string
	for _, step := range workflowModel(t).Jobs["build-and-upload"].Steps {
		if step.Name == "Build archive" {
			script = step.Run
		}
	}
	if script == "" {
		t.Fatal("build-and-upload has no Build archive step")
	}
	checkout, stubs := t.TempDir(), t.TempDir()
	if err := os.CopyFS(filepath.Join(checkout, "share"), os.DirFS(filepath.Join("..", "..", "share"))); err != nil {
		t.Fatal(err)
	}
	for name, body := range map[string]string{
		"go":  "#!/bin/sh\nwhile [ $# -gt 0 ]; do [ \"$1\" = -o ] && printf 'atm\\n' > \"$2\"; shift; done\n",
		"git": "#!/bin/sh\necho abc1234\n",
	} {
		if err := os.WriteFile(filepath.Join(stubs, name), []byte(body), 0o755); err != nil {
			t.Fatal(err)
		}
	}
	env := filepath.Join(t.TempDir(), "github_env")
	cmd := exec.Command("bash", "-c", script)
	cmd.Dir = checkout
	cmd.Env = append(os.Environ(), "PATH="+stubs+string(os.PathListSeparator)+os.Getenv("PATH"), "GOOS=linux",
		"GOARCH=amd64", "TAG=v9.9.9", "GITHUB_ENV="+env, "COPYFILE_DISABLE=1")
	if out, err := cmd.CombinedOutput(); err != nil {
		t.Fatalf("Build archive: %v\n%s", err, out)
	}
	archive, ok := strings.CutPrefix(strings.TrimSpace(readFile(t, env)), "ARCHIVE=")
	if !ok {
		t.Fatalf("Build archive exported no ARCHIVE: %q", readFile(t, env))
	}
	return filepath.Join(checkout, archive)
}

// archiveEntries returns every entry name of the gzipped tar at path, in order, and the names of its regular files.
func archiveEntries(t *testing.T, path string) (names, files []string) {
	t.Helper()
	f, err := os.Open(path)
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = f.Close() }()
	zr, err := gzip.NewReader(f)
	if err != nil {
		t.Fatal(err)
	}
	tr := tar.NewReader(zr)
	for {
		h, err := tr.Next()
		if err == io.EOF {
			return names, files
		}
		if err != nil {
			t.Fatal(err)
		}
		names = append(names, h.Name)
		if h.Typeflag == tar.TypeReg {
			files = append(files, h.Name)
		}
	}
}
