package cli

import (
	"archive/tar"
	"bytes"
	"compress/gzip"
	"context"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"slices"
	"strings"
	"time"

	"github.com/thellmwhisperer/agentic-team-member/internal/share"
)

// published is a GitHub release of atm and its assets.
type published struct {
	Tag    string `json:"tag_name"`
	Assets []struct {
		Name string `json:"name"`
		URL  string `json:"browser_download_url"`
	} `json:"assets"`
}

// release is "latest" or "tags/<tag>" of this product's releases; ATM_GITHUB_API stands in for GitHub's API.
func release(which string) (published, error) {
	api := os.Getenv("ATM_GITHUB_API")
	if api == "" {
		api = "https://api.github.com"
	}
	var rel published
	b, err := get(api + "/repos/thellmwhisperer/agentic-team-member/releases/" + which)
	if err == nil {
		err = json.Unmarshal(b, &rel)
	}
	return rel, err
}

func get(url string) ([]byte, error) {
	resp, err := http.Get(url) //nolint:gosec // the URL is GitHub's, or the release's own asset
	if err != nil {
		return nil, err
	}
	defer func() { _ = resp.Body.Close() }()
	if resp.StatusCode != http.StatusOK {
		return nil, fmt.Errorf("%s: %s", url, resp.Status)
	}
	return io.ReadAll(resp.Body)
}

func (r published) asset(name string) ([]byte, error) {
	for _, a := range r.Assets {
		if a.Name == name {
			return get(a.URL)
		}
	}
	return nil, fmt.Errorf("release %s publishes no %s", r.Tag, name)
}

// contents are the atm and the texts, its share/atm by path under it, inside this machine's archive, once its
// sha256 matches the release's checksums.txt; texts is nil for an archive without share/atm.
func (r published) contents() (bin []byte, texts map[string][]byte, err error) {
	name := fmt.Sprintf("atm-%s-%s-%s.tar.gz", r.Tag, runtime.GOOS, runtime.GOARCH)
	archive, err := r.asset(name)
	if err != nil {
		return nil, nil, err
	}
	sums, err := r.asset("checksums.txt")
	if err != nil {
		return nil, nil, err
	}
	sum := sha256.Sum256(archive)
	if !slices.Contains(strings.Split(string(sums), "\n"), hex.EncodeToString(sum[:])+"  "+name) {
		return nil, nil, fmt.Errorf("the checksum of %s does not match checksums.txt: nothing was touched", name)
	}
	zr, err := gzip.NewReader(bytes.NewReader(archive))
	if err != nil {
		return nil, nil, err
	}
	tr := tar.NewReader(zr)
	for {
		h, err := tr.Next()
		if errors.Is(err, io.EOF) {
			break
		}
		if err != nil {
			return nil, nil, fmt.Errorf("%s: %w", name, err)
		}
		text, isText := strings.CutPrefix(h.Name, "share/atm/")
		switch {
		case h.Name == "atm":
			bin, err = io.ReadAll(tr)
		case isText && h.Typeflag == tar.TypeReg:
			if !filepath.IsLocal(text) {
				return nil, nil, fmt.Errorf("%s carries %s, outside share/atm", name, h.Name)
			}
			if texts == nil {
				texts = map[string][]byte{}
			}
			texts[text], err = io.ReadAll(tr)
		}
		if err != nil {
			return nil, nil, fmt.Errorf("%s: %w", name, err)
		}
	}
	if bin == nil {
		return nil, nil, fmt.Errorf("%s carries no atm", name)
	}
	return bin, texts, nil
}

// swap puts bin at target and texts, when the archive carries them, at the share/atm beside it, each by rename,
// the previous ones kept next to them until bin answers --version as tag from there within 20 seconds; else the
// previous ones come back.
func swap(target string, bin []byte, texts map[string][]byte, tag string) error {
	previous, dir := target+".previous", share.Beside(target)
	for _, p := range []string{previous, dir + ".previous"} {
		if _, err := os.Lstat(p); err == nil {
			return fmt.Errorf("refusing update: %s already exists", p)
		} else if !errors.Is(err, os.ErrNotExist) {
			return err
		}
	}
	f, err := os.CreateTemp(filepath.Dir(target), ".atm-update-*")
	if err != nil {
		return err
	}
	defer func() { _ = os.Remove(f.Name()) }()
	_, err = f.Write(bin)
	if err = errors.Join(err, f.Chmod(0o755), f.Close()); err != nil {
		return err
	}
	undoTexts := func() error { return nil }
	if texts != nil {
		// defaults.yaml is the machine's, written once by install.sh and maybe edited since: it outlives the texts.
		if b, err := os.ReadFile(filepath.Join(dir, "defaults.yaml")); err == nil {
			texts["defaults.yaml"] = b
		} else if !errors.Is(err, os.ErrNotExist) {
			return err
		}
		staged, err := stage(dir, texts)
		defer func() { _ = os.RemoveAll(staged) }()
		if err == nil {
			undoTexts, err = swapIn(staged, dir, dir+".previous")
		}
		if err != nil {
			return err
		}
	}
	undo, err := swapIn(f.Name(), target, previous)
	if err != nil {
		return errors.Join(err, undoTexts())
	}
	ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
	defer cancel()
	cmd := exec.CommandContext(ctx, target, "--version")
	cmd.WaitDelay = time.Second
	out, err := cmd.Output()
	if err != nil || !strings.HasPrefix(string(out), "atm "+tag+" ") {
		if rerr := errors.Join(undo(), undoTexts()); rerr != nil {
			return fmt.Errorf("atm %s does not answer --version, and the previous atm, kept at %s, "+
				"could not come back: %w", tag, previous, rerr)
		}
		return fmt.Errorf("atm %s does not answer --version (%q, %v): the previous atm is back", tag, out, err)
	}
	_ = os.Remove(previous) // on Windows it is the running binary, and stays
	_ = os.RemoveAll(dir + ".previous")
	return nil
}

// stage writes texts, by path under it, into a new directory beside dir.
func stage(dir string, texts map[string][]byte) (string, error) {
	if err := os.MkdirAll(filepath.Dir(dir), 0o755); err != nil {
		return "", err
	}
	staged, err := os.MkdirTemp(filepath.Dir(dir), ".atm-update-*")
	if err == nil {
		err = os.Chmod(staged, 0o755)
	}
	for name, b := range texts {
		path := filepath.Join(staged, filepath.FromSlash(name))
		if err == nil {
			err = os.MkdirAll(filepath.Dir(path), 0o755)
		}
		if err == nil {
			err = os.WriteFile(path, b, 0o644)
		}
	}
	return staged, err
}

// swapIn renames staged to path, a path already there kept at previous; undo puts path back as it was.
func swapIn(staged, path, previous string) (undo func() error, err error) {
	had := true
	if err := os.Rename(path, previous); errors.Is(err, os.ErrNotExist) {
		had = false
	} else if err != nil {
		return nil, err
	}
	undo = func() error {
		err := os.RemoveAll(path)
		if had {
			err = errors.Join(err, os.Rename(previous, path))
		}
		return err
	}
	if err := os.Rename(staged, path); err != nil {
		return nil, errors.Join(err, undo())
	}
	return undo, nil
}
