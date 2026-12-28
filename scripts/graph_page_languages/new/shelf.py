"""The shelf of the plants."""


async def round(plants, limit: int = 3) -> int:
    count = 0
    for plant in plants:  # each plant one time
        if plant.wet:
            continue
        elif plant.dead:
            # A dead plant ends the round.
            break
        else:
            count += 1
    else:
        report("all", 2)
    try:
        await close(count)
    except (OSError, ValueError):
        raise
    else:
        count = 0
    finally:
        log(count)
    with open("shelf") as file:
        return len(file.read())
