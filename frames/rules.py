# SPDX-FileCopyrightText: 2026 Sigmastone OÜ
# SPDX-License-Identifier: MPL-2.0

"""Writes ``rules.json``: cases of every operation on the rules of an instrument, each with its answer.

The answers come from the definitions of the operations, computed here with fractions and whole numbers of any size.
Nothing of an SDK is used, so the file is a reference that the SDK of every language is held to, this crate's included.

    python frames/rules.py

A case names an instrument of ``instruments``, an operation and its arguments, and has either ``result`` or ``error``.
An amount is decimal text with its places, and the places are part of the answer. ``null`` is "no order". ``value_f64``
is a JSON number that the operation takes as a float.
"""

from __future__ import annotations

import json
from fractions import Fraction
from pathlib import Path

MAX_SCALE = 28
MAX_WHOLE = 2**96 - 1

INSTRUMENTS = {
    # BTCUSDT on Binance, as its exchange information gave the filters on 2026-10-09.
    "btcusdt": {
        "price_tick": "0.01",
        "price_min": "0.01",
        "price_max": "1000000",
        "quantity_step": "0.00001",
        "quantity_min": "0.00001",
        "quantity_max": "9000",
        "notional_min": "5",
        "notional_max": "9000000",
        "notional_applies_to_market": True,
        "base_places": 8,
        "quote_places": 8,
    },
    # The same grid as a venue writes it, with eight places.
    "eight_places": {"price_tick": "0.01000000", "quantity_step": "0.00001000", "notional_min": "5.00000000"},
    # A US stock: whole shares, cents from one dollar up and hundredths of a cent below.
    "stock": {
        "price_tick": "0.01",
        "price_tick_below": {"below": "1", "tick": "0.0001"},
        "quantity_step": "1",
        "notional_min": "1",
    },
    "step_only": {"quantity_step": "0.00001"},
    "coarse": {"price_tick": "0.05", "quantity_step": "7"},
    "fine": {"price_tick": "0.000000000000000001", "quantity_step": "0.000000000000000001", "notional_min": "0.1"},
    "minimum_quantity": {"quantity_step": "0.001", "quantity_min": "0.01"},
    "minimum_below_zero": {"quantity_step": "1", "notional_min": "-100"},
    "none": {},
}

CASES = [
    # The two cases of the report that started the exact numbers.
    ("btcusdt", "floor_quantity", {"quantity": "0.00029"}),
    ("btcusdt", "floor_quantity", {"quantity": "0.0001999999999"}),
    ("btcusdt", "price", {"value_f64": 50599.99999999999, "rounding": "nearest"}),
    ("btcusdt", "sellable", {"balance": "0.00029", "price": "50600"}),
    ("btcusdt", "sellable", {"balance": "0.0001999999999", "price": "50600.00"}),
    # A quantity on the step, in each form of the step.
    ("btcusdt", "floor_quantity", {"quantity": "0.123456789"}),
    ("btcusdt", "floor_quantity", {"quantity": "0.000009"}),
    ("btcusdt", "floor_quantity", {"quantity": "0"}),
    ("btcusdt", "floor_quantity", {"quantity": "1"}),
    ("btcusdt", "floor_quantity", {"quantity": "1.500000000000"}),
    ("btcusdt", "floor_quantity", {"quantity": "-0.000011"}),
    ("btcusdt", "floor_quantity", {"quantity": "-0.00001"}),
    ("btcusdt", "floor_quantity", {"quantity": "0.0000000000000000000000000001"}),
    ("btcusdt", "floor_quantity", {"quantity": "79228162514264337593543950335"}),
    ("btcusdt", "floor_quantity", {"quantity": "792281625142643375935439.50335"}),
    ("btcusdt", "floor_quantity", {"quantity": "7922816251426433759354395.0335"}),
    ("eight_places", "floor_quantity", {"quantity": "0.00029"}),
    ("eight_places", "floor_quantity", {"quantity": "0.123456789"}),
    ("eight_places", "floor_quantity", {"quantity": "792281625142643375935.12345678"}),
    ("eight_places", "floor_quantity", {"quantity": "79228162514264337593543950335"}),
    ("stock", "floor_quantity", {"quantity": "12.9"}),
    ("stock", "floor_quantity", {"quantity": "1200"}),
    ("coarse", "floor_quantity", {"quantity": "69999.99999999999999999999999"}),
    ("coarse", "floor_quantity", {"quantity": "79228162514264337593543950335"}),
    ("fine", "floor_quantity", {"quantity": "0.1234567890123456789012345678"}),
    ("none", "floor_quantity", {"quantity": "1.5"}),
    # A price on the tick, in each direction and on both sides of zero.
    ("btcusdt", "price", {"value": "50000.005", "rounding": "down"}),
    ("btcusdt", "price", {"value": "50000.005", "rounding": "up"}),
    ("btcusdt", "price", {"value": "50000.005", "rounding": "nearest"}),
    ("btcusdt", "price", {"value": "50000.004999999999999999999", "rounding": "nearest"}),
    ("btcusdt", "price", {"value": "50000", "rounding": "nearest"}),
    ("btcusdt", "price", {"value": "50000.010", "rounding": "up"}),
    ("btcusdt", "price", {"value": "-1.005", "rounding": "nearest"}),
    ("btcusdt", "price", {"value": "-1.005", "rounding": "down"}),
    ("btcusdt", "price", {"value": "-1.005", "rounding": "up"}),
    ("btcusdt", "price", {"value": "-0.004", "rounding": "up"}),
    ("btcusdt", "price", {"value": "-0.004", "rounding": "nearest"}),
    ("btcusdt", "price", {"value": "0.004", "rounding": "down"}),
    ("btcusdt", "price", {"value": "79228162514264337593543950335", "rounding": "nearest"}),
    ("btcusdt", "price", {"value": "792281625142643375935439503.35", "rounding": "nearest"}),
    ("btcusdt", "price", {"value": "7922816251426433759354395.0334", "rounding": "up"}),
    ("btcusdt", "price", {"value_f64": 50000.004, "rounding": "nearest"}),
    ("btcusdt", "price", {"value_f64": 0.30000000000000004, "rounding": "up"}),
    ("btcusdt", "price", {"value_f64": 1e22, "rounding": "nearest"}),
    ("btcusdt", "price", {"value_f64": 1e-07, "rounding": "nearest"}),
    ("btcusdt", "price", {"value_f64": 1e-07, "rounding": "up"}),
    ("btcusdt", "price", {"value_f64": -1.005, "rounding": "nearest"}),
    ("btcusdt", "price", {"value_f64": 50600.0, "rounding": "down"}),
    ("btcusdt", "price", {"value_f64": 1e30, "rounding": "nearest"}),
    ("btcusdt", "price", {"value_f64": 1.2345678901234567e-15, "rounding": "nearest"}),
    ("eight_places", "price", {"value": "50599.99999999999", "rounding": "nearest"}),
    ("coarse", "price", {"value": "1.02", "rounding": "nearest"}),
    ("coarse", "price", {"value": "1.025", "rounding": "nearest"}),
    ("coarse", "price", {"value": "1.03", "rounding": "nearest"}),
    ("coarse", "price", {"value": "-1.025", "rounding": "nearest"}),
    ("stock", "price", {"value": "0.12345", "rounding": "down"}),
    ("stock", "price", {"value": "1.2345", "rounding": "down"}),
    ("stock", "price", {"value": "0.99996", "rounding": "up"}),
    ("stock", "price", {"value": "0.99996", "rounding": "down"}),
    ("stock", "price", {"value": "1", "rounding": "nearest"}),
    ("fine", "price", {"value": "0.1234567890123456785", "rounding": "nearest"}),
    ("step_only", "price", {"value": "10.005", "rounding": "nearest"}),
    ("none", "price", {"value_f64": 10.005, "rounding": "nearest"}),
    ("btcusdt", "is_on_tick", {"price": "50000.01"}),
    ("btcusdt", "is_on_tick", {"price": "50000.010000"}),
    ("btcusdt", "is_on_tick", {"price": "50000.005"}),
    ("btcusdt", "is_on_tick", {"price": "0"}),
    ("btcusdt", "is_on_tick", {"price": "-0.01"}),
    ("stock", "is_on_tick", {"price": "0.9999"}),
    ("stock", "is_on_tick", {"price": "1.0001"}),
    ("none", "is_on_tick", {"price": "10.005"}),
    # The product is exact, or there is none.
    ("btcusdt", "notional", {"quantity": "0.00029", "price": "50600.00"}),
    ("none", "notional", {"quantity": "1.5", "price": "10"}),
    ("none", "notional", {"quantity": "-1.5", "price": "10"}),
    ("none", "notional", {"quantity": "0", "price": "-10.00"}),
    ("none", "notional", {"quantity": "0.000000000000001", "price": "0.0000000000001"}),
    ("none", "notional", {"quantity": "0.000000000000001", "price": "0.00000000000001"}),
    ("none", "notional", {"quantity": "0.000000000000002", "price": "0.00000000000005"}),
    ("none", "notional", {"quantity": "0.00000000000000200", "price": "0.0000000000000500"}),
    ("none", "notional", {"quantity": "1.2345678901234567890", "price": "1.2345678901"}),
    ("none", "notional", {"quantity": "1.23456789012345678901", "price": "1.23456789"}),
    ("none", "notional", {"quantity": "12345678901234567890", "price": "1234567890"}),
    ("none", "notional", {"quantity": "12345678901234567890", "price": "12345678900"}),
    ("none", "notional", {"quantity": "79228162514264337593543950335", "price": "1.0000000000000000000000000000"}),
    ("none", "notional", {"quantity": "79228162514264337593543950335", "price": "1.1"}),
    ("none", "notional", {"quantity": "7922816251426433759354395033.5", "price": "10.0"}),
    # What one order sells of a balance.
    ("btcusdt", "sellable", {"balance": "0.000009", "price": "50000"}),
    ("btcusdt", "sellable", {"balance": "0.00009999", "price": "50000"}),
    ("btcusdt", "sellable", {"balance": "0.0001", "price": "50000"}),
    ("btcusdt", "sellable", {"balance": "0.0001", "price": "49999.99"}),
    ("btcusdt", "sellable", {"balance": "9500.123456789", "price": "50000"}),
    ("btcusdt", "sellable", {"balance": "0", "price": "50000"}),
    ("btcusdt", "sellable", {"balance": "-1", "price": "50000"}),
    ("btcusdt", "sellable", {"balance": "1", "price": "0"}),
    ("btcusdt", "sellable", {"balance": "1", "price": "-50000"}),
    ("eight_places", "sellable", {"balance": "0.00010999", "price": "50000"}),
    ("eight_places", "sellable", {"balance": "0.00009999", "price": "50000"}),
    ("fine", "sellable", {"balance": "0.3333333333333333333333333333", "price": "0.3333333333333333333333333333"}),
    ("fine", "sellable", {"balance": "0.3333333333333333333333333333", "price": "0.2999999999999999999999999999"}),
    ("fine", "sellable", {"balance": "79228162514.264337593543950335", "price": "79228162514264337593543950335"}),
    ("minimum_quantity", "sellable", {"balance": "0.0099", "price": "1"}),
    ("minimum_quantity", "sellable", {"balance": "0.0109", "price": "1"}),
    ("minimum_below_zero", "sellable", {"balance": "5", "price": "-1"}),
    ("minimum_below_zero", "sellable", {"balance": "5", "price": "-20"}),
    ("minimum_below_zero", "sellable", {"balance": "5", "price": "-20.01"}),
    ("minimum_below_zero", "sellable", {"balance": "5", "price": "0"}),
    ("stock", "sellable", {"balance": "12.9", "price": "0.08"}),
    ("stock", "sellable", {"balance": "12.9", "price": "0.09"}),
    ("none", "sellable", {"balance": "1.5", "price": "10"}),
    # What cash pays for.
    ("btcusdt", "affordable", {"cash": "1000", "price": "50000"}),
    ("btcusdt", "affordable", {"cash": "1000", "price": "50600.01"}),
    ("btcusdt", "affordable", {"cash": "4.99", "price": "50000"}),
    ("btcusdt", "affordable", {"cash": "5", "price": "50000"}),
    ("btcusdt", "affordable", {"cash": "1000", "price": "0"}),
    ("btcusdt", "affordable", {"cash": "1000", "price": "-1"}),
    ("btcusdt", "affordable", {"cash": "0", "price": "50000"}),
    ("btcusdt", "affordable", {"cash": "-1000", "price": "50000"}),
    ("btcusdt", "affordable", {"cash": "1000000000000", "price": "50000"}),
    ("eight_places", "affordable", {"cash": "1000.00", "price": "50600.01"}),
    ("step_only", "affordable", {"cash": "1000", "price": "3"}),
    ("step_only", "affordable", {"cash": "0.07", "price": "0.007"}),
    ("step_only", "affordable", {"cash": "123456.789", "price": "0.123456789"}),
    ("step_only", "affordable", {"cash": "99999.99999999", "price": "33333.33333333"}),
    ("step_only", "affordable", {"cash": "1", "price": "0.0000000000000000000000000003"}),
    ("step_only", "affordable", {"cash": "79228162514264337593543950335", "price": "0.0000000000000000000000000001"}),
    ("step_only", "affordable", {"cash": "79228162514264337593543950335", "price": "1"}),
    ("step_only", "affordable", {"cash": "79228162514264337593543950335", "price": "0.99999"}),
    ("step_only", "affordable", {"cash": "-79228162514264337593543950335", "price": "0.0000000000000000000000000001"}),
    ("coarse", "affordable", {"cash": "69999.99999999999999999999999", "price": "1"}),
    ("coarse", "affordable", {"cash": "20.999", "price": "1.0000000000000000000000000000"}),
    ("fine", "affordable", {"cash": "1", "price": "3"}),
    ("fine", "affordable", {"cash": "0.0999999999999999999", "price": "1"}),
    ("stock", "affordable", {"cash": "0.99", "price": "0.0999"}),
    ("stock", "affordable", {"cash": "100", "price": "33.34"}),
    ("none", "affordable", {"cash": "100", "price": "10"}),
    ("none", "affordable", {"cash": "100", "price": "0"}),
]


class Refused(Exception):
    """An operation without an answer. The argument is the reason, as every SDK spells it."""


def read(text: str) -> tuple[int, int]:
    """The whole number, with its sign, and the places of an amount written as text."""
    negative = text.startswith("-")
    digits, _, fraction = text.lstrip("-").partition(".")
    whole = int(digits + fraction)
    assert whole <= MAX_WHOLE and len(fraction) <= MAX_SCALE, f"{text} is not an amount, so no SDK can read the case"
    return (-whole if negative else whole), len(fraction)


def value_of(amount: tuple[int, int]) -> Fraction:
    return Fraction(amount[0], 10 ** amount[1])


def fit(whole: int, places: int) -> tuple[int, int]:
    """The amount of a whole number and its places. Zeros at the end go only as far as they have to."""
    while places > MAX_SCALE or (places > 0 and abs(whole) > MAX_WHOLE):
        whole, rest = divmod(whole, 10)
        if rest:
            raise Refused("overflow")
        places -= 1
    if abs(whole) > MAX_WHOLE:
        raise Refused("overflow")
    return whole, places


def write(amount: tuple[int, int]) -> str:
    whole, places = amount
    digits = str(abs(whole)).rjust(places + 1, "0")
    text = digits if places == 0 else f"{digits[:-places]}.{digits[-places:]}"
    return f"-{text}" if whole < 0 else text


def shortest(number: float) -> tuple[int, int]:
    """The shortest decimal that reads back as the same float, as an amount."""
    sign, digits, exponent = __import__("decimal").Decimal(repr(number)).as_tuple()
    whole = int("".join(map(str, digits))) * (-1 if sign else 1)
    if abs(exponent) > 100:
        raise Refused("not_a_number")
    try:
        return fit(whole * 10**exponent, 0) if exponent > 0 else fit(whole, -exponent)
    except Refused:
        raise Refused("not_a_number") from None


def on_grid(value: Fraction, step: tuple[int, int], rounding: str) -> tuple[int, int]:
    """The multiple of the step in the direction named, with the places of the step."""
    size = value_of(step)
    if size <= 0:
        raise Refused("overflow")
    count = value / size
    below = count.numerator // count.denominator
    if count == below:
        chosen = below
    elif rounding == "down":
        chosen = below
    elif rounding == "up":
        chosen = below + 1
    else:
        middle = below + Fraction(1, 2)
        # A value half way between two goes to the one further from zero.
        chosen = below + 1 if count > middle or (count == middle and count > 0) else below
    return fit(chosen * step[0], step[1])


class Instrument:
    def __init__(self, rules: dict) -> None:
        self.rules = rules

    def amount(self, name: str) -> tuple[int, int] | None:
        return read(self.rules[name]) if name in self.rules else None

    def tick_at(self, price: Fraction) -> tuple[int, int]:
        finer = self.rules.get("price_tick_below")
        if finer is not None and price < value_of(read(finer["below"])):
            return read(finer["tick"])
        tick = self.amount("price_tick")
        if tick is None:
            raise Refused("no_tick")
        return tick

    def step(self) -> tuple[int, int]:
        step = self.amount("quantity_step")
        if step is None:
            raise Refused("no_step")
        return step

    def floor_quantity(self, quantity: str) -> str:
        return write(on_grid(value_of(read(quantity)), self.step(), "down"))

    def price(self, rounding: str, value: str | None = None, value_f64: float | None = None) -> str:
        amount = read(value) if value is not None else shortest(value_f64)
        return write(on_grid(value_of(amount), self.tick_at(value_of(amount)), rounding))

    def is_on_tick(self, price: str) -> bool:
        at = value_of(read(price))
        tick = value_of(self.tick_at(at))
        return tick > 0 and (at / tick).denominator == 1

    def notional(self, quantity: str, price: str) -> str:
        (units, unit_places), (cost, cost_places) = read(quantity), read(price)
        return write(fit(units * cost, unit_places + cost_places))

    def capped(self, quantity: tuple[int, int]) -> tuple[int, int]:
        largest = self.amount("quantity_max")
        if largest is not None and value_of(quantity) > value_of(largest):
            return on_grid(value_of(largest), self.step(), "down")
        return quantity

    def orderable(self, quantity: tuple[int, int], price: Fraction) -> str | None:
        units = value_of(quantity)
        least = self.amount("quantity_min")
        if units <= 0 or (least is not None and units < value_of(least)):
            return None
        least = self.amount("notional_min")
        if least is not None and units * price < value_of(least):
            return None
        return write(quantity)

    def sellable(self, balance: str, price: str) -> str | None:
        quantity = self.capped(on_grid(value_of(read(balance)), self.step(), "down"))
        return self.orderable(quantity, value_of(read(price)))

    def affordable(self, cash: str, price: str) -> str | None:
        money, cost = value_of(read(cash)), value_of(read(price))
        if cost <= 0:
            raise Refused("price_not_positive")
        step = self.step()
        if value_of(step) <= 0:
            raise Refused("overflow")
        steps = money / (cost * value_of(step))
        quantity = fit((steps.numerator // steps.denominator) * step[0], step[1])
        return self.orderable(self.capped(quantity), cost)


def main() -> None:
    cases = []
    for instrument, operation, arguments in CASES:
        case = {"instrument": instrument, "operation": operation, **arguments}
        try:
            case["result"] = getattr(Instrument(INSTRUMENTS[instrument]), operation)(**arguments)
        except Refused as refused:
            case["error"] = refused.args[0]
        cases.append(case)
    document = {"instruments": INSTRUMENTS, "cases": cases}
    lines = ["{", '  "instruments": {']
    names = list(INSTRUMENTS)
    for name in names:
        comma = "" if name == names[-1] else ","
        lines.append(f"    {json.dumps(name)}: {json.dumps(document['instruments'][name])}{comma}")
    lines += ["  },", '  "cases": [']
    for index, case in enumerate(cases):
        comma = "" if index == len(cases) - 1 else ","
        lines.append(f"    {json.dumps(case)}{comma}")
    lines += ["  ]", "}", ""]
    Path(__file__).with_name("rules.json").write_text("\n".join(lines), encoding="ascii", newline="\n")
    print(f"{len(cases)} cases")


if __name__ == "__main__":
    main()
