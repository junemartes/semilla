package shelf

// Sort puts the plants in order until the time ends.
func Sort(plants []Plant, done <-chan bool) int {
	moved := 0
outer:
	for {
		select {
		case <-done:
			return moved
		case plant := <-queue:
			switch plant.Kind {
			case "fern":
				moved++
				fallthrough
			case "moss":
				water(plant, 2)
			default:
				break outer
			}
		}
	}
	defer func() {
		report(moved)
	}()
	return moved
}
