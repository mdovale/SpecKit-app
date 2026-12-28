using System.Text;

namespace SpecKit.Core.Tests;

internal static class NpyFile
{
    public static void Write(string path, double[] values)
    {
        string header = "{'descr': '<f8', 'fortran_order': False, 'shape': (" + values.Length + ",), }";
        int prefix = 10;
        int pad = 64 - ((prefix + header.Length + 1) % 64);
        if (pad == 64)
        {
            pad = 0;
        }
        header = header + new string(' ', pad) + "\n";
        using var stream = File.Create(path);
        stream.Write([0x93, (byte)'N', (byte)'U', (byte)'M', (byte)'P', (byte)'Y', 1, 0]);
        ushort length = (ushort)header.Length;
        stream.WriteByte((byte)(length & 0xff));
        stream.WriteByte((byte)(length >> 8));
        stream.Write(Encoding.ASCII.GetBytes(header));
        foreach (double value in values)
        {
            stream.Write(BitConverter.GetBytes(value));
        }
    }

    public static double[] Ramp(int count)
    {
        var values = new double[count];
        for (int i = 0; i < count; i++)
        {
            values[i] = Math.Sin(2 * Math.PI * i / 32.0);
        }
        return values;
    }
}
