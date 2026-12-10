import 'package:flutter/material.dart';

/// Fiat On-Ramp & Off-Ramp à¦¸à¦¾à¦°à§à¦­à¦¿à¦¸ (Onmeta = India UPI/Bank, Transak = Global Card)
class BuyCryptoSheet extends StatefulWidget {
  final String walletAddress;

  const BuyCryptoSheet({
    super.key,
    required this.walletAddress,
  });

  static Future<void> show(
    BuildContext context, {
    required String walletAddress,
  }) {
    return showModalBottomSheet(
      context: context,
      isScrollControlled: true,
      backgroundColor: Colors.transparent,
      builder: (_) => BuyCryptoSheet(walletAddress: walletAddress),
    );
  }

  @override
  State<BuyCryptoSheet> createState() => _BuyCryptoSheetState();
}

class _BuyCryptoSheetState extends State<BuyCryptoSheet> {
  bool _isBuyTab = true;
  String _selectedRegion = 'INDIA';
  String _selectedCashoutProvider = 'Onmeta';
  String _selectedToken = 'USDT';
  String _selectedCashoutToken = 'USDT';
  String _selectedNetwork = 'Polygon';

  final List<String> _tokens = ['USDT', 'USDC', 'BNB', 'POL', 'ETH'];
  final List<String> _cashoutTokens = ['USDT', 'USDC', 'BNB', 'POL'];
  final List<String> _networks = ['Polygon', 'BSC', 'Ethereum', 'Base'];
  @override
  Widget build(BuildContext context) {
    return Container(
      constraints: BoxConstraints(
        maxHeight: MediaQuery.of(context).size.height * 0.9,
      ),
      decoration: BoxDecoration(
        color: const Color(0xFF070A10),
        borderRadius: const BorderRadius.vertical(top: Radius.circular(24)),
        border: Border.all(color: Colors.white12),
      ),
      child: SafeArea(
        top: false,
        child: SingleChildScrollView(
          padding: EdgeInsets.fromLTRB(
            20,
            12,
            20,
            MediaQuery.of(context).viewInsets.bottom + 24,
          ),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Center(
                child: Container(
                  width: 40,
                  height: 4,
                  decoration: BoxDecoration(
                    color: Colors.white24,
                    borderRadius: BorderRadius.circular(2),
                  ),
                ),
              ),
              const SizedBox(height: 12),
              const Text(
                'Buy & Cashout',
                style: TextStyle(
                  color: Colors.white,
                  fontSize: 18,
                  fontWeight: FontWeight.w700,
                ),
              ),
              const SizedBox(height: 14),
              Container(
                padding: const EdgeInsets.all(12),
                decoration: BoxDecoration(
                  color: const Color(0xFFF59E0B).withValues(alpha: 0.1),
                  borderRadius: BorderRadius.circular(10),
                  border: Border.all(
                    color: const Color(0xFFF59E0B).withValues(alpha: 0.4),
                  ),
                ),
                child: const Text(
                  'Provider checkout is unavailable in this build. No purchase, deposit, or cashout can be submitted here.',
                  style: TextStyle(color: Color(0xFFFCD34D), fontSize: 12),
                ),
              ),
              const SizedBox(height: 14),
              Container(
                padding: const EdgeInsets.all(4),
                decoration: BoxDecoration(
                  color: const Color(0xFF131A2A),
                  borderRadius: BorderRadius.circular(14),
                ),
                child: Row(
                  children: [
                    _buildTabButton('Buy Crypto', _isBuyTab, () {
                      setState(() => _isBuyTab = true);
                    }),
                    _buildTabButton('Safe Cashout', !_isBuyTab, () {
                      setState(() => _isBuyTab = false);
                    }),
                  ],
                ),
              ),
              const SizedBox(height: 16),
              if (_isBuyTab) ...[
                Row(
                  children: [
                    Expanded(
                      child: _buildProviderCard(
                        title: 'India (UPI / IMPS)',
                        subtitle: 'Onmeta checkout unavailable',
                        selected: _selectedRegion == 'INDIA',
                        onTap: () => setState(() => _selectedRegion = 'INDIA'),
                      ),
                    ),
                    const SizedBox(width: 10),
                    Expanded(
                      child: _buildProviderCard(
                        title: 'Global (Card)',
                        subtitle: 'Transak checkout unavailable',
                        selected: _selectedRegion == 'GLOBAL',
                        onTap: () => setState(() => _selectedRegion = 'GLOBAL'),
                      ),
                    ),
                  ],
                ),
                const SizedBox(height: 14),
              ] else ...[
                Row(
                  children: [
                    Expanded(
                      child: _buildProviderCard(
                        title: 'Onmeta Off-Ramp',
                        subtitle: 'Checkout unavailable',
                        selected: _selectedCashoutProvider == 'Onmeta',
                        onTap: () =>
                            setState(() => _selectedCashoutProvider = 'Onmeta'),
                      ),
                    ),
                    const SizedBox(width: 10),
                    Expanded(
                      child: _buildProviderCard(
                        title: 'Onramp.money',
                        subtitle: 'Checkout unavailable',
                        selected: _selectedCashoutProvider == 'Onramp',
                        onTap: () =>
                            setState(() => _selectedCashoutProvider = 'Onramp'),
                      ),
                    ),
                  ],
                ),
                const SizedBox(height: 14),
              ],
              Row(
                children: [
                  Expanded(
                    child: _buildDropdown(
                      label: 'Coin',
                      value: _isBuyTab ? _selectedToken : _selectedCashoutToken,
                      items: _isBuyTab ? _tokens : _cashoutTokens,
                      onChanged: (value) {
                        if (value == null) return;
                        setState(() {
                          if (_isBuyTab) {
                            _selectedToken = value;
                          } else {
                            _selectedCashoutToken = value;
                          }
                        });
                      },
                    ),
                  ),
                  const SizedBox(width: 10),
                  Expanded(
                    child: _buildDropdown(
                      label: 'Network',
                      value: _selectedNetwork,
                      items: _networks,
                      onChanged: (value) {
                        if (value != null) {
                          setState(() => _selectedNetwork = value);
                        }
                      },
                    ),
                  ),
                ],
              ),
              const SizedBox(height: 20),
              SizedBox(
                width: double.infinity,
                height: 48,
                child: ElevatedButton(
                  onPressed: null,
                  style: ElevatedButton.styleFrom(
                    backgroundColor: const Color(0xFF00E599),
                    foregroundColor: const Color(0xFF041A12),
                    disabledBackgroundColor: const Color(0xFF18202B),
                    disabledForegroundColor: const Color(0xFF94A3B8),
                    side: const BorderSide(color: Color(0xFF2A3647)),
                    elevation: 0,
                    shape: RoundedRectangleBorder(
                      borderRadius: BorderRadius.circular(14),
                    ),
                  ),
                  child: const Text(
                    'Provider checkout unavailable',
                    style: TextStyle(
                      fontWeight: FontWeight.bold,
                      fontSize: 15,
                    ),
                  ),
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }

  Widget _buildTabButton(String title, bool active, VoidCallback onTap) {
    return Expanded(
      child: GestureDetector(
        onTap: onTap,
        child: Container(
          padding: const EdgeInsets.symmetric(vertical: 10),
          decoration: BoxDecoration(
            color: active ? const Color(0xFF10B981) : Colors.transparent,
            borderRadius: BorderRadius.circular(10),
          ),
          alignment: Alignment.center,
          child: Text(
            title,
            style: TextStyle(
              color: active ? Colors.black : Colors.white70,
              fontWeight: FontWeight.w700,
              fontSize: 13,
            ),
          ),
        ),
      ),
    );
  }

  Widget _buildProviderCard({
    required String title,
    required String subtitle,
    required bool selected,
    required VoidCallback onTap,
  }) {
    return GestureDetector(
      onTap: onTap,
      child: Container(
        padding: const EdgeInsets.all(12),
        decoration: BoxDecoration(
          color: const Color(0xFF131A2A),
          borderRadius: BorderRadius.circular(12),
          border: Border.all(
            color: selected ? const Color(0xFF10B981) : Colors.white12,
            width: selected ? 1.5 : 1,
          ),
        ),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text(
              title,
              style: const TextStyle(
                color: Colors.white,
                fontWeight: FontWeight.w600,
                fontSize: 13,
              ),
            ),
            const SizedBox(height: 2),
            Text(
              subtitle,
              style: const TextStyle(color: Colors.white54, fontSize: 11),
            ),
          ],
        ),
      ),
    );
  }

  Widget _buildDropdown({
    required String label,
    required String value,
    required List<String> items,
    required ValueChanged<String?> onChanged,
  }) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(label,
            style: const TextStyle(color: Colors.white54, fontSize: 12)),
        const SizedBox(height: 6),
        Container(
          padding: const EdgeInsets.symmetric(horizontal: 12),
          decoration: BoxDecoration(
            color: const Color(0xFF131A2A),
            borderRadius: BorderRadius.circular(12),
            border: Border.all(color: Colors.white12),
          ),
          child: DropdownButtonHideUnderline(
            child: DropdownButton<String>(
              value: value,
              isExpanded: true,
              dropdownColor: const Color(0xFF131A2A),
              style: const TextStyle(color: Colors.white, fontSize: 13),
              items: items
                  .map((e) => DropdownMenuItem(value: e, child: Text(e)))
                  .toList(),
              onChanged: onChanged,
            ),
          ),
        ),
      ],
    );
  }
}
