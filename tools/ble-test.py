# SPDX-License-Identifier: Apache-2.0
"""Check the BLE peripheral over the air. Requires bleak and a BLE adapter."""
import asyncio

from bleak import BleakClient, BleakScanner

SERVICE = "72331d41-5787-4cab-b894-00666c690001"
VALUE = "72331d41-5787-4cab-b894-00666c690002"


async def check():
    peripheral = await BleakScanner.find_device_by_filter(
        lambda _, adv: adv.local_name == "FlintOS" and SERVICE in adv.service_uuids,
        timeout=20,
    )
    if peripheral is None:
        raise RuntimeError("No FlintOS advertisement with the probe service")
    async with BleakClient(peripheral, timeout=15) as client:
        before = await client.read_gatt_char(VALUE, use_cached=False)
        if len(before) != 1:
            raise RuntimeError("Expected a one-byte test value")
        value = bytes([before[0] ^ 42])
        await client.write_gatt_char(VALUE, value, response=True)
        if await client.read_gatt_char(VALUE, use_cached=False) != value:
            raise RuntimeError("Read-back differs from write")
        print("PASS BLE advertise, connect, read, write and read-back")


if __name__ == "__main__":
    asyncio.run(asyncio.wait_for(check(), timeout=55))
