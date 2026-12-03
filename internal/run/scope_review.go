package run

import (
	"os"
	"path/filepath"
	"slices"
	"strings"
)

// reviewScratch empties the worker's scratch directory under the run's directory and so outside the clone,
// when the policy requires a fresh directory, and points TMPDIR and the clone boundary check at it.
func (a *agent) reviewScratch(name string) (string, error) {
	dir := filepath.Join(a.dir, name+"-scratch")
	var err error
	if a.limits.ScratchPerCall {
		var root *os.Root
		root, err = os.OpenRoot(a.dir)
		if err == nil {
			defer func() { _ = root.Close() }()
			err = drop(root, name+"-scratch", nil)
		}
	}
	if err != nil && !os.IsNotExist(err) {
		return "", err
	}
	if err := os.MkdirAll(dir, 0o755); err != nil {
		return "", err
	}
	a.env = append(slices.DeleteFunc(slices.Clone(a.env), func(kv string) bool {
		return strings.HasPrefix(kv, "TMPDIR=")
	}), "TMPDIR="+dir)
	a.scratch = dir
	return dir, nil
}
