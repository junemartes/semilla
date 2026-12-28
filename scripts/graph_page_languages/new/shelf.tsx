export const load = (path: string) => async (limit: number) => {
  switch (limit) {
    case 0:
      warn(path, 2)
    case 1: {
      return null
    }
    default:
      limit--
  }
  const found = await fetch(path)
  return found.json()
}

export function Shelf({ plants }: Props) {
  const [open, setOpen] = useState(false)
  useEffect(() => {
    setOpen(true)
  }, [plants])
  const style = {
    color: 'green',
    width: 2,
  }
  if (!open)
    return null
  return (
    <ul onClick={() => {
      setOpen(false)
    }} style={style}>
      {plants.map(plant => <li key={plant.id}>{plant.name}</li>)}
    </ul>
  )
}
