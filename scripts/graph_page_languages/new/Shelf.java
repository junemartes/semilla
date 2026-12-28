package shelf;

class Shelf {
    @Override
    public int count(int kind) throws IOException {
        synchronized (this) {
            size++;
        }
        int found = switch (kind) {
            case 1 -> 2;
            default -> {
                log("other");
                yield 3;
            }
        };
        try (var file = open()) {
            return file.read() + found;
        } finally {
            close(2);
        }
    }
}
