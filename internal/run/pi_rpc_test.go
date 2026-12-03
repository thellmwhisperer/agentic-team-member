package run

import "testing"

// pi ends every automatic compaction with auto_compaction_end, but only one that compacted carries its result:
// an aborted one, or one whose summary call failed, says so without a result and compacted nothing.
func TestPiCountsOnlyTheCompactionsThatCompacted(t *testing.T) {
	var s stream
	for _, l := range []string{
		`{"type":"auto_compaction_end","aborted":false,"willRetry":false,"errorMessage":"no API key"}`,
		`{"type":"auto_compaction_end","aborted":true,"willRetry":false}`,
		`{"type":"auto_compaction_end","result":null,"aborted":false,"willRetry":false}`,
		`{"type":"auto_compaction_end","result":{"summary":"so far","firstKeptEntryId":"e1","tokensBefore":200000},` +
			`"aborted":false,"willRetry":true}`,
	} {
		s.piReply([]byte(l))
	}
	if s.compactions != 1 {
		t.Fatalf("pi compacted once, counted %d", s.compactions)
	}
}
