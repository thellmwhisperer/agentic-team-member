// Package share contains the fallback policy for installations without a complete defaults file.
package share

import _ "embed"

//go:embed atm/defaults.yaml
var Defaults []byte
