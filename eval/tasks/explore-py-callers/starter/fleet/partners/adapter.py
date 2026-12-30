"""What a partner is told a delivery should cost."""

from fleet.billing import rates


class PartnerAdapter:
    """`scheme` names the rate the partner agreed to: `legacy` or `zone`."""

    def __init__(self, name, scheme="legacy"):
        self.name = name
        self.scheme = scheme

    def _rate(self):
        return getattr(rates, f"{self.scheme}_rate")

    def estimate(self, km, kind="truck"):
        return self._rate()(km, kind)

    def label(self):
        return f"{self.name} ({self.scheme})"
