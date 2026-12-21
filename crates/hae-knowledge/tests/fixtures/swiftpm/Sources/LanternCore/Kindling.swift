func kindle(_ heat: Int) -> Int {
    heat * 2
}

extension Flame {
    public func flicker() -> Int {
        burn() + 1
    }
}

public actor Keeper {
    var flames: [Flame] = []

    public func tend(_ flame: Flame) {
        flames.append(flame)
    }
}
