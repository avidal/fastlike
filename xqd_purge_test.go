package fastlike

import "testing"

func TestPurgeForgetsTheOtherSurrogateKeys(t *testing.T) {
	c := NewCache()
	insert := func(surrogateKeys ...string) {
		c.Insert([]byte("key"), &CacheWriteOptions{MaxAgeNs: 1e12, SurrogateKeys: surrogateKeys}).FinishWrite()
	}

	insert("pop", "global")
	c.PurgeSurrogateKey("pop")
	if len(c.objects) != 0 || len(c.surrogateIndex) != 0 {
		t.Errorf("after the purge: %d objects and index %v, want nothing", len(c.objects), c.surrogateIndex)
	}

	insert("pop")
	if purged := c.PurgeSurrogateKey("global"); purged != 0 {
		t.Errorf("a key that only the purged object had removed %d objects, want 0", purged)
	}
	if c.Lookup([]byte("key"), &CacheLookupOptions{}).Object == nil {
		t.Error("the new object is gone")
	}
}
