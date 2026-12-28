#include <vector>

template <typename T>
int Shelf<T>::water(int days) const {
#ifdef SLOW
  if (days > 3) {
    wait(days);
  }
#endif
  switch (days) {
    case 1:
      return 1;
    case 2:
      throw Error("dry", 1);
  }
  do {
    days--;
  } while (days > 0);
  std::for_each(plants.begin(), plants.end(), [&](const Plant &plant) {
    plant.water();
  });
  return days;
}
