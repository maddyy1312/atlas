"""Read JSON and binary Unity Addressables catalogs without executing game code.

Binary field order follows ContentCatalogData.Deserialize, BinarySerialization,
ObjectInitializationData and SerializedType in the installed managed build.
Return the JSON table representation used by Atlas's dependency resolvers.
"""
import base64
import json
import struct
from pathlib import Path

LIMIT = 128 * 1024 * 1024


class Reader:
    def __init__(self, data):
        self.data, self.pos = data, 0

    def take(self, size):
        if size < 0 or size > len(self.data) - self.pos:
            raise ValueError("Truncated Addressables catalog")
        start = self.pos
        self.pos += size
        return self.data[start:self.pos]

    def count(self, limit=2_000_000):
        value = struct.unpack("<i", self.take(4))[0]
        if not 0 <= value <= limit:
            raise ValueError("Invalid Addressables array length")
        return value

    def string(self):
        length = 0
        for shift in range(0, 35, 7):
            byte = self.take(1)[0]
            length |= (byte & 127) << shift
            if byte < 128:
                if length > LIMIT:
                    raise ValueError("Oversized Addressables string")
                return self.take(length).decode("utf-8")
        raise ValueError("Invalid Addressables string length")

    def strings(self):
        return [self.string() for _ in range(self.count())]

    def blob(self):
        return self.take(self.count(LIMIT))

    def initialization(self):
        # id, serialized type's assembly/class, provider data
        return [self.string() for _ in range(4)]


def decode(data):
    if len(data) > LIMIT:
        raise ValueError("Oversized Addressables catalog")
    if data.lstrip(b"\xef\xbb\xbf \r\n\t").startswith(b"{"):
        return json.loads(data.decode("utf-8-sig"))
    reader = Reader(data)
    locator = reader.string()
    if locator != "AddressablesMainContentCatalog":
        raise ValueError("Unsupported binary Addressables catalog")
    reader.initialization()
    reader.initialization()
    for _ in range(reader.count(10_000)):
        reader.initialization()
    providers = reader.strings()
    ids = reader.strings()
    key = reader.blob()
    start = reader.pos
    for _ in range(reader.count()):
        reader.take(4)  # key data offset
        reader.take(reader.count() * 4)
    buckets = data[start:reader.pos]
    entries, extra = reader.blob(), reader.blob()
    for _ in range(reader.count(10_000)):
        reader.string()  # assembly
        reader.string()  # class
    if reader.pos != len(data):
        raise ValueError("Trailing binary Addressables data")
    encode = lambda value: base64.b64encode(value).decode("ascii")
    return dict(m_LocatorId=locator, m_ProviderIds=providers, m_InternalIds=ids,
                m_KeyDataString=encode(key), m_BucketDataString=encode(buckets),
                m_EntryDataString=encode(entries), m_ExtraDataString=encode(extra))


def load(path):
    with Path(path).open("rb") as file:
        return decode(file.read(LIMIT + 1))
