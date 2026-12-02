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
		"GOARCH=amd64", "TAG=v9.9.9", "GITHUB_ENV="+env)
	if out, err := cmd.CombinedOutput(); err != nil {
		t.Fatalf("Build archive: %v\n%s", err, out)
	}
	archive, ok := strings.CutPrefix(strings.TrimSpace(readFile(t, env)), "ARCHIVE=")
	if !ok {
		t.Fatalf("Build archive exported no ARCHIVE: %q", readFile(t, env))
	}
	f, err := os.Open(filepath.Join(checkout, archive))
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = f.Close() }()
	zr, err := gzip.NewReader(f)
	if err != nil {
		t.Fatal(err)
	}
	var names, files []string
	tr := tar.NewReader(zr)
	for {
		h, err := tr.Next()
		if err == io.EOF {
			break
		}
		if err != nil {
			t.Fatal(err)
		}
		names = append(names, h.Name)
		if h.Typeflag == tar.TypeReg {
			files = append(files, h.Name)
		}
	}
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
