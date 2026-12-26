package fastlike

import "testing"

func TestPurgeForgetsTheOtherSurrogateKeys(t *testing.T) {
	c := NewCache()
	c.Insert([]byte("key"), &CacheWriteOptions{SurrogateKeys: []string{"tag", "old-tag"}})
	c.PurgeSurrogateKey("tag")
	c.Insert([]byte("key"), &CacheWriteOptions{SurrogateKeys: []string{"tag"}})
	if purged := c.PurgeSurrogateKey("old-tag"); purged != 0 {
		t.Errorf("purging the old surrogate key removed %d keys, want 0", purged)
	}
}
